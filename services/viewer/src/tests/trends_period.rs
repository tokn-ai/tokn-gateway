use rusqlite::{params, Connection};
use tempfile::TempDir;
use time::macros::date;
use tokn_persistence::UsageDb;

use crate::{trends_period, DbPaths, OperationActivity, TrendModel};

fn store() -> (TempDir, DbPaths) {
  let dir = tempfile::tempdir().unwrap();
  let paths = DbPaths {
    usage_db: dir.path().join("usage.db"),
    sessions_db: dir.path().join("sessions.db"),
    requests_dir: dir.path().join("requests"),
  };
  (dir, paths)
}

#[test]
fn bounds_are_checked_before_accessing_storage() {
  let (_dir, paths) = store();
  for (day, count) in [
    ("2024-02-29", 0),
    ("2024-02-29", 366),
    ("2023-02-29", 1),
    ("2024-2-29", 1),
    ("2024-03-01T12:00Z", 1),
    ("0000-01-01", 2),
    ("-9999-01-01", 365),
  ] {
    assert!(trends_period(&paths, day, count).is_err());
  }
  assert!(trends_period(&paths, "2024-02-29", 365).unwrap().is_empty());
  assert!(!paths.usage_db.exists());
  std::fs::write(&paths.usage_db, "broken").unwrap();
  assert!(trends_period(&paths, "2024-02-29", 1).is_err());
}

#[test]
fn year_and_disjoint_batches_cover_the_same_utc_midnights_and_leap_day() {
  const DAY: i64 = 86_400_000;
  let (_dir, paths) = store();
  drop(UsageDb::open(&paths.usage_db).unwrap());
  let conn = Connection::open(&paths.usage_db).unwrap();
  let end = date!(2024 - 03 - 01).midnight().assume_utc().unix_timestamp() * 1_000;
  let start = end - 364 * DAY;
  for ts in [
    start - 1,
    start,
    start + DAY - 1,
    end - 7 * DAY,
    end - 1,
    end,
    end + DAY - 1,
    end + DAY,
  ] {
    conn
      .execute(
        r#"INSERT INTO requests (ts, model, usage_json) VALUES (?1, 'test', '{"input":4,"output":2}')"#,
        [ts],
      )
      .unwrap();
  }
  drop(conn);

  let year = trends_period(&paths, "2024-03-01", 365).unwrap();
  assert_eq!(year.len(), 365);
  assert_eq!(year[0].activity.day, "2023-03-03");
  assert_eq!(year[0].activity.requests, 2);
  assert_eq!(year[0].models[0].total_tokens, Some(12));
  assert_eq!(year[1].activity.day, "2023-03-04");
  assert_eq!(year[1].activity.total_tokens, Some(0));
  assert_eq!(year[1].activity.cached_tokens, Some(0));
  assert!(year[1].models.is_empty());
  assert_eq!(year[363].activity.day, "2024-02-29");
  assert_eq!(year[364].activity.requests, 2);
  assert_eq!(year.iter().map(|day| day.activity.requests).sum::<u64>(), 6);
  assert_eq!(
    year.iter().map(|day| day.activity.total_tokens.unwrap()).sum::<u64>(),
    36
  );
  let mut month = trends_period(&paths, "2024-02-23", 23).unwrap();
  month.extend(trends_period(&paths, "2024-03-01", 7).unwrap());
  assert_eq!(month, year[335..]);
  assert_eq!(month, trends_period(&paths, "2024-03-01", 30).unwrap());
  assert!(!paths.requests_dir.exists());
}

#[test]
fn daily_and_model_totals_share_provider_reports_and_preserve_unknowns() {
  let (_dir, paths) = store();
  drop(UsageDb::open(&paths.usage_db).unwrap());
  let conn = Connection::open(&paths.usage_db).unwrap();
  for (model, provider, account, usage) in [
    (
      "a",
      Some("z"),
      "one",
      Some(r#"{"input":10,"output":4,"cache_read":8,"total":17}"#),
    ),
    ("a", Some("z"), "two", Some(r#"{"input":5,"output":2}"#)),
    ("a", Some("b,c"), "two", Some(r#"{"input":3,"output":-2}"#)),
    ("a", None, "two", Some(r#"{"total":9}"#)),
    ("b", Some(""), "two", Some(r#"{"input":0,"cache_read":0}"#)),
    ("c", None, "one", Some("invalid")),
    ("c", None, "one", None),
  ] {
    conn
      .execute(
        "INSERT INTO requests (ts, model, provider_id, account_id, usage_json) VALUES (0, ?1, ?2, ?3, ?4)",
        params![model, provider, account, usage],
      )
      .unwrap();
  }
  let day = trends_period(&paths, "1970-01-01", 1).unwrap().pop().unwrap();
  assert_eq!(day.activity.requests, 7);
  assert_eq!(day.activity.input_tokens, Some(18));
  assert_eq!(day.activity.output_tokens, Some(6));
  assert_eq!(day.activity.total_tokens, Some(36));
  assert_eq!(day.activity.cached_tokens, Some(8));
  assert_eq!(day.models.len(), 3);
  assert_eq!(
    day.models[0],
    TrendModel {
      model: "a".into(),
      providers: vec!["b,c".into(), "z".into()],
      requests: 4,
      input_tokens: Some(18),
      output_tokens: Some(6),
      cached_tokens: Some(8),
      total_tokens: Some(36),
    }
  );
  assert!(day.models[1].providers.is_empty());
  assert_eq!(day.models[1].input_tokens, Some(0));
  assert_eq!(day.models[1].output_tokens, None);
  assert_eq!(day.models[1].cached_tokens, Some(0));
  assert_eq!(day.models[2].requests, 2);
  assert_eq!(day.models[2].total_tokens, None);
  let wire = serde_json::to_value(day).unwrap();
  assert_eq!(wire["day"], "1970-01-01");
  assert_eq!(wire["total_tokens"], 36);
  assert_eq!(wire["models"][0]["requests"], 4);
  assert!(wire.get("activity").is_none());
}

#[test]
fn approval_and_web_are_disjoint_metadata_subsets_of_daily_and_model_usage() {
  let (_dir, paths) = store();
  drop(UsageDb::open(&paths.usage_db).unwrap());
  let conn = Connection::open(&paths.usage_db).unwrap();
  conn.execute_batch(
    r#"INSERT INTO requests (ts, endpoint, model, usage_json, status, request_error, ctx_json) VALUES
      (0, 'responses', 'codex-auto-review', '{"total":12,"input":3}', 200, NULL, '{"latency_ms":0}'),
      (1, '/v1/responses', 'codex-auto-review', '{"input":4,"output":3}', 200, 'error', '{"latency_ms":50}'),
      (2, 'responses', 'codex-auto-review', 'malformed', 503, 'error', 'malformed'),
      (3, 'responses', 'codex-auto-review-other', '{"total":2}', 200, NULL, NULL),
      (4, 'responses_compact', 'codex-auto-review', '{"total":3}', 200, NULL, NULL),
      (5, 'messages', 'codex-auto-review', NULL, 200, NULL, NULL),
      (6, '/other?next=/backend-api/codex/alpha/search', 'm', NULL, 200, NULL, NULL),
      (7, '/backend-api/codex/alpha/search?batch=1', 'm', NULL, 200, NULL, '{"latency_ms":-1}'),
      (86399999, 'https://example.invalid/backend-api/codex/alpha/search', 'codex-auto-review', NULL, 429, NULL, '{"latency_ms":123}'),
      (86400000, 'web', 'm', '{"total":0}', NULL, NULL, NULL);"#,
  ).unwrap();
  drop(conn);
  let rows = trends_period(&paths, "1970-01-02", 2).unwrap();
  let day = &rows[0];
  assert_eq!(day.activity.requests, 9);
  assert_eq!(day.activity.total_tokens, Some(24));
  assert_eq!(day.models.iter().map(|m| m.requests).sum::<u64>(), 9);
  assert_eq!(day.models.iter().filter_map(|m| m.total_tokens).sum::<u64>(), 24);
  assert_eq!(
    day.approval.as_ref().unwrap(),
    &OperationActivity {
      requests: 3,
      failed: 2,
      latency_ms: vec![0, 50],
      total_tokens: Some(19),
    }
  );
  assert_eq!(
    day.web.as_ref().unwrap(),
    &OperationActivity {
      requests: 2,
      failed: 1,
      latency_ms: vec![123],
      total_tokens: None,
    }
  );
  let wire = serde_json::to_value(&rows[1]).unwrap();
  assert!(wire.get("approval").is_none());
  assert_eq!(
    wire["web"],
    serde_json::json!({"requests":1,"failed":0,"total_tokens":0,"latency_ms":[]})
  );
  assert!(!paths.requests_dir.exists());
}

#[test]
fn legacy_operations_use_available_latency_and_token_columns() {
  let (_dir, paths) = store();
  let conn = Connection::open(&paths.usage_db).unwrap();
  conn
    .execute_batch(
      "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY);
     INSERT INTO schema_migrations VALUES (4);
     CREATE TABLE requests (ts, model, endpoint, status, latency_ms, input_tok, output_tok, cached_tok);
     INSERT INTO requests VALUES (0, 'codex-auto-review', 'responses', 500, 123, 3, 2, 1);",
    )
    .unwrap();
  drop(conn);
  let day = trends_period(&paths, "1970-01-01", 1).unwrap().pop().unwrap();
  let approval = day.approval.unwrap();
  assert_eq!(approval.failed, 1);
  assert_eq!(approval.latency_ms, vec![123]);
  assert_eq!(approval.total_tokens, Some(5));
  assert_eq!(approval.total_tokens, day.activity.total_tokens);
  assert!(day.web.is_none());
}

#[test]
fn legacy_versions_preserve_counts_and_available_token_fields_without_migration() {
  for (version, columns, values, cache) in [
    (0, "", "", None),
    (
      3,
      ", model, provider_id, prompt_tok, completion_tok",
      ", 'm', 'p', 25, 7",
      None,
    ),
    (
      4,
      ", model, provider_id, input_tok, output_tok, cached_tok",
      ", 'm', 'p', 25, 7, 18",
      Some(18),
    ),
  ] {
    let (_dir, paths) = store();
    let conn = Connection::open(&paths.usage_db).unwrap();
    if version != 0 {
      conn
        .execute_batch(&format!(
          "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY);
         INSERT INTO schema_migrations VALUES ({version});"
        ))
        .unwrap();
    }
    conn
      .execute_batch(&format!(
        "CREATE TABLE requests (ts INTEGER{columns});
       INSERT INTO requests VALUES (0{values});"
      ))
      .unwrap();
    drop(conn);
    let before = std::fs::read(&paths.usage_db).unwrap();
    let day = trends_period(&paths, "1970-01-01", 1).unwrap().pop().unwrap();
    assert_eq!(day.activity.requests, 1);
    assert_eq!(day.activity.total_tokens, (version != 0).then_some(32));
    assert!(day.approval.is_none());
    assert!(day.web.is_none());
    assert_eq!(day.models.len(), 1);
    let model = &day.models[0];
    assert_eq!(model.model, if version == 0 { "unknown" } else { "m" });
    assert_eq!(model.total_tokens, day.activity.total_tokens);
    assert_eq!(model.cached_tokens, cache);
    assert_eq!(std::fs::read(&paths.usage_db).unwrap(), before);
  }
}
