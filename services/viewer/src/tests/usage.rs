use rusqlite::params;
use time::{Date, Month};
use tokn_persistence::usage::UsageDb;

use super::support::tempdir;
use crate::{daily_activity, get_session_usage, usage::daily_activity_at};

#[test]
fn reporting_empty_usage_keeps_storage_unmodified() {
  let root = tempfile::tempdir().unwrap();
  let db = root.path().join("not-created").join("usage.db");
  assert!(
    crate::usage_summary(&db, std::time::Duration::from_secs(3600), None, None)
      .unwrap()
      .is_empty()
  );
  assert!(!db.parent().unwrap().exists());
}

#[test]
fn daily_activity_counts_complete_utc_date_buckets() {
  const DAY_MS: i64 = 86_400_000;
  let dir = tempdir();
  let usage_db = dir.join("usage.db");
  drop(UsageDb::open(&usage_db).unwrap());
  let conn = rusqlite::Connection::open(&usage_db).unwrap();
  let today = Date::from_calendar_date(2024, Month::March, 1)
    .unwrap()
    .midnight()
    .assume_utc()
    .unix_timestamp()
    * 1_000;
  let first_day = today - 364 * DAY_MS;
  for ts in [
    first_day - 1,
    first_day,
    first_day + DAY_MS - 1,
    today - DAY_MS,
    today - 1,
    today,
    today + DAY_MS - 1,
    today + DAY_MS,
  ] {
    conn
      .execute("INSERT INTO requests (ts, model) VALUES (?1, 'test-model')", [ts])
      .unwrap();
  }
  drop(conn);

  let activity = daily_activity_at(&usage_db, today + 12 * 60 * 60 * 1_000).unwrap();
  assert_eq!(activity.len(), 365);
  assert_eq!(activity[0].day, "2023-03-03");
  assert_eq!(activity[0].requests, 2);
  assert_eq!(activity[1].day, "2023-03-04");
  assert_eq!(activity[1].requests, 0);
  assert_eq!(activity[363].day, "2024-02-29");
  assert_eq!(activity[363].requests, 2);
  assert_eq!(activity[364].day, "2024-03-01");
  assert_eq!(activity[364].requests, 2);
  assert_eq!(activity.iter().map(|day| day.requests).sum::<u64>(), 6);
}

#[test]
fn daily_activity_distinguishes_missing_and_unreadable_usage_storage() {
  let dir = tempdir();
  let usage_db = dir.join("usage.db");
  assert!(daily_activity(&usage_db).unwrap().is_empty());
  assert!(!usage_db.exists());

  std::fs::write(&usage_db, "invalid database").unwrap();
  assert!(daily_activity(&usage_db).is_err());
}

#[test]
fn daily_activity_reads_reported_tokens_only_for_the_last_thirty_utc_days() {
  const DAY: i64 = 86_400_000;
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("usage.db");
  drop(UsageDb::open(&path).unwrap());
  let conn = rusqlite::Connection::open(&path).unwrap();
  let today = 20_000 * DAY;
  for (ts, usage) in [
    (today - 29 * DAY - 1, Some(r#"{"total":1000}"#)),
    (today - 29 * DAY, Some(r#"{"total":31}"#)),
    (today - 1, None),
    (today - 1, Some("broken json")),
    (today, Some(r#"{"input":40,"output":5,"total":47,"cache_read":30}"#)),
    (today + 10, Some(r#"{"input":10,"output":6,"cache_read":-1}"#)),
    (today + 20, Some(r#"{"input":"invalid","output":-100}"#)),
    (today + 30, Some("broken json")),
    (today + DAY, Some(r#"{"total":1000}"#)),
  ] {
    conn
      .execute(
        "INSERT INTO requests (ts, model, usage_json) VALUES (?1, 'test', ?2)",
        params![ts, usage],
      )
      .unwrap();
  }
  let days = daily_activity_at(&path, today + 100).unwrap();
  let old = &days[334];
  assert_eq!((old.requests, old.total_tokens), (1, None));
  let first = &days[335];
  assert_eq!(
    (first.requests, first.total_tokens, first.input_tokens),
    (1, Some(31), None)
  );
  let empty = &days[362];
  assert_eq!(
    (empty.requests, empty.total_tokens, empty.cached_tokens),
    (0, Some(0), Some(0))
  );
  let unreported = &days[363];
  assert_eq!(
    (unreported.requests, unreported.total_tokens, unreported.cached_tokens),
    (2, None, None)
  );
  let latest = &days[364];
  assert_eq!(latest.requests, 4);
  assert_eq!(latest.input_tokens, Some(50));
  assert_eq!(latest.output_tokens, Some(11));
  assert_eq!(latest.cached_tokens, Some(30));
  assert_eq!(latest.total_tokens, Some(63));
}

#[test]
fn legacy_daily_and_session_usage_agree_without_migration() {
  let dir = tempfile::tempdir().unwrap();
  for (version, columns, values, cache, reasoning) in [
    (3, "prompt_tok, completion_tok", "25, 7", None, None),
    (
      4,
      "input_tok, output_tok, cached_tok, reasoning_tok",
      "25, 7, 18, 3",
      Some(18),
      Some(3),
    ),
  ] {
    let path = dir.path().join(format!("usage-{version}.db"));
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn
      .execute_batch(&format!(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY);
         INSERT INTO schema_migrations VALUES ({version});
         CREATE TABLE requests (ts INTEGER, request_id TEXT, session_id TEXT, {columns});
         INSERT INTO requests VALUES (1750000000000, 'request', 'session', {values});"
      ))
      .unwrap();
    let days = daily_activity_at(&path, 1_750_000_000_000).unwrap();
    let latest = days.last().unwrap();
    assert_eq!(latest.input_tokens, Some(25));
    assert_eq!(latest.output_tokens, Some(7));
    assert_eq!(latest.total_tokens, Some(32));
    assert_eq!(latest.cached_tokens, cache);
    let session = get_session_usage(&path, "session").unwrap().unwrap();
    assert_eq!(session.total_tokens, latest.total_tokens);
    assert_eq!(session.cache_read_tokens, cache);
    assert_eq!(session.reasoning_tokens, reasoning);
    assert_eq!(crate::schema::read_schema_version(&conn).unwrap(), version);
  }
}

#[test]
fn unversioned_usage_with_only_timestamps_still_reports_counts() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("unversioned.db");
  rusqlite::Connection::open(&path)
    .unwrap()
    .execute_batch("CREATE TABLE requests(ts INTEGER); INSERT INTO requests VALUES (1750000000000);")
    .unwrap();
  let days = daily_activity_at(&path, 1_750_000_000_000).unwrap();
  let latest = days.last().unwrap();
  assert_eq!((latest.requests, latest.total_tokens), (1, None));
}

#[test]
fn missing_usage_database_has_no_session_usage_and_is_not_created() {
  let dir = tempdir();
  let usage_db = dir.join("usage.db");

  assert_eq!(get_session_usage(&usage_db, "session-1").unwrap(), None);
  assert!(!usage_db.exists());
}

#[test]
fn session_usage_aggregates_only_matching_usage_database_rows() {
  let dir = tempdir();
  let usage_db = dir.join("usage.db");
  drop(UsageDb::open(&usage_db).unwrap());
  let conn = rusqlite::Connection::open(&usage_db).unwrap();
  for (request_id, session_id, usage_json) in [
    (
      "request-1",
      "session-1",
      Some(r#"{"input":100,"output":20,"total":120,"cache_read":80,"reasoning":5}"#),
    ),
    (
      "request-2",
      "session-1",
      Some(r#"{"input":200,"output":30,"cache_read":120,"cache_write":10,"reasoning":7}"#),
    ),
    ("request-3", "session-1", None),
    ("request-other", "session-2", Some(r#"{"input":999}"#)),
  ] {
    conn
      .execute(
        "INSERT INTO requests (ts, session_id, request_id, model, usage_json)
         VALUES (1784444800000, ?1, ?2, 'gpt-test', ?3)",
        params![session_id, request_id, usage_json],
      )
      .unwrap();
  }
  drop(conn);

  let usage = get_session_usage(&usage_db, "session-1").unwrap().unwrap();
  assert_eq!(usage.request_count, 3);
  assert_eq!(usage.requests_with_usage, 2);
  assert_eq!(usage.input_tokens, Some(300));
  assert_eq!(usage.output_tokens, Some(50));
  assert_eq!(usage.total_tokens, Some(350));
  assert_eq!(usage.cache_read_tokens, Some(200));
  assert_eq!(usage.cache_write_tokens, Some(10));
  assert_eq!(usage.reasoning_tokens, Some(12));
  assert_eq!(usage.requests.len(), 3);
  let request_1 = usage
    .requests
    .iter()
    .find(|request| request.request_id == "request-1")
    .unwrap();
  assert_eq!(request_1.context_tokens, Some(100));
  assert_eq!(request_1.input_delta_tokens, Some(20));
  assert_eq!(request_1.output_tokens, Some(20));
  let request_2 = usage
    .requests
    .iter()
    .find(|request| request.request_id == "request-2")
    .unwrap();
  assert_eq!(request_2.context_tokens, Some(200));
  assert_eq!(request_2.input_delta_tokens, Some(80));
  assert_eq!(request_2.output_tokens, Some(30));
  assert_eq!(get_session_usage(&usage_db, "missing").unwrap(), None);
}
