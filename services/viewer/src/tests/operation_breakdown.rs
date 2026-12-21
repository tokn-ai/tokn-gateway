use rusqlite::{params, Connection};
use serde_json::json;
use tempfile::TempDir;
use time::macros::date;
use tokn_core::endpoint::{APPROVAL_MODEL, WEB_PATH};
use tokn_maintenance::{archive_requests_once, migrate_request_archives, ArchiveFormat};
use tokn_persistence::{requests::open_day_db, UsageDb};

use crate::{operation_breakdown, trends_period, DbPaths, OperationBreakdown};

const DAY: &str = "2000-01-01";
const START: i64 = 946_684_800_000;
const END: i64 = START + 86_400_000;

fn store() -> (TempDir, DbPaths) {
  let dir = tempfile::tempdir().unwrap();
  let paths = DbPaths {
    usage_db: dir.path().join("usage.db"),
    sessions_db: dir.path().join("sessions.db"),
    requests_dir: dir.path().join("requests"),
  };
  (dir, paths)
}

fn decision(outcome: &str) -> String {
  let content = json!([{"type":"output_text","text":json!({"outcome":outcome}).to_string()}]);
  json!({"status":"completed","output":[{"role":"assistant","type":"message","content":content}]}).to_string()
}

type Capture<'a> = (&'a str, i64, &'a str, u16, Option<&'a str>, &'a str, &'a str);

fn seed(paths: &DbPaths, captures: &[Capture<'_>]) {
  drop(UsageDb::open(&paths.usage_db).unwrap());
  let usage = Connection::open(&paths.usage_db).unwrap();
  let db = open_day_db(&paths.requests_dir.join(format!("{DAY}.db"))).unwrap();
  for &(id, ts, endpoint, status, error, request, response) in captures {
    usage
      .execute(
        "INSERT INTO requests(ts, request_id, endpoint, model, status, request_error) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![ts, id, endpoint, APPROVAL_MODEL, status, error],
      )
      .unwrap();
    db.execute(
      "INSERT INTO request_connection(request_id, ts, endpoint, status, request_error) VALUES (?1, ?2, ?3, ?4, ?5)",
      params![id, ts, endpoint, status, error],
    )
    .unwrap();
    db.execute(
      "INSERT INTO request_metadata(request_id, model) VALUES (?1, ?2)",
      params![id, APPROVAL_MODEL],
    )
    .unwrap();
    db.execute(
      "INSERT INTO request_downstream(request_id, inbound_req_body, inbound_resp_body) VALUES (?1, ?2, ?3)",
      params![id, request, response],
    )
    .unwrap();
  }
}

fn cursor(paths: &DbPaths) -> String {
  trends_period(paths, DAY, 1)
    .unwrap()
    .pop()
    .unwrap()
    .operation_cursor
    .unwrap()
}

#[test]
fn reviews_and_batched_web_commands_are_counted_from_live_and_archived_captures() {
  let (_dir, paths) = store();
  let path = paths.requests_dir.join(format!("{DAY}.db"));
  let allow = decision("allow");
  let deny = format!(
    "data: {{\"type\":\"response.completed\",\"response\":{}}}\n\n",
    decision("deny")
  );
  let batch = json!({"commands":{
    "search_query":[{"q":"first"},{"q":"second"},{"q":"third"}],
    "open":[{"ref_id":"turn1search0"}],
    "click":[{"ref_id":"turn1view0","id":0}],
    "find":[{"ref_id":"turn1view1","pattern":"test"}]
  }})
  .to_string();
  let query = r#"{"commands":{"search_query":[{"q":"retry"}]}}"#;
  seed(
    &paths,
    &[
      ("allowed", START, "responses", 200, None, "{}", &allow),
      ("denied", START, "responses", 200, None, "{}", &deny),
      ("failed", START, "responses", 500, None, "{}", &allow),
      ("aborted", START, "responses", 200, Some("cancelled"), "{}", &deny),
      ("mismatch", START, "responses", 200, None, "{}", &allow),
      ("unlinked", START, "responses", 200, None, "{}", &allow),
      ("unrecorded", START, "responses", 200, None, "{}", "{}"),
      ("batch", START, WEB_PATH, 200, None, &batch, &allow),
      ("rate-limited", START, WEB_PATH, 429, None, query, "{}"),
      ("malformed", START, WEB_PATH, 200, None, r#"{"commands":42}"#, "{}"),
      ("unrelated", START, "messages", 200, None, query, &allow),
    ],
  );
  // Some recordings retain only the provider's reply or request.
  Connection::open(&path)
    .unwrap()
    .execute_batch(
      "UPDATE request_metadata SET model = 'other' WHERE request_id = 'mismatch';
       INSERT INTO request_upstream(request_id, outbound_req_body, outbound_resp_body)
         SELECT request_id, inbound_req_body, inbound_resp_body FROM request_downstream
         WHERE request_id IN ('denied', 'batch');
       DELETE FROM request_downstream WHERE request_id IN ('denied', 'batch');",
    )
    .unwrap();
  Connection::open(&paths.usage_db)
    .unwrap()
    .execute(
      "UPDATE requests SET request_id = NULL WHERE request_id = 'unlinked'",
      [],
    )
    .unwrap();
  let day = trends_period(&paths, DAY, 1).unwrap().pop().unwrap();
  let approval = day.approval.unwrap();
  let web = day.web.unwrap();
  assert_eq!((approval.requests, approval.failed), (7, 2));
  assert_eq!((web.requests, web.failed), (3, 1));
  let cursor = day.operation_cursor.unwrap();
  let check = || {
    let result = operation_breakdown(&paths, DAY, &cursor).unwrap();
    assert_eq!((result.accepted, result.rejected), (1, 1));
    assert_eq!((result.queries, result.fetches, result.web_classified), (4, 3, 2));
    let ids = ["rate-limited", "batch", "malformed", "allowed", "missing"].map(str::to_owned);
    let labels = crate::get_web_actions(&paths.requests_dir, DAY, &ids).unwrap();
    assert_eq!(labels.len(), 2);
    assert_eq!((labels["batch"].queries, labels["batch"].fetches), (3, 3));
    assert_eq!((labels["rate-limited"].queries, labels["rate-limited"].fetches), (1, 0));
  };
  let before = std::fs::read(&path).unwrap();
  check();
  assert_eq!(before, std::fs::read(&path).unwrap());
  archive_requests_once(&paths.requests_dir, date!(2000 - 01 - 10), 1, ArchiveFormat::Zstd).unwrap();
  std::fs::remove_file(&path).unwrap();
  check();
  migrate_request_archives(&paths.requests_dir, Some("pack.zst"), true).unwrap();
  std::fs::remove_file(path.with_extension("db.zstd")).unwrap();
  check();
}

#[test]
fn scans_give_the_live_writer_a_chance_to_commit_between_captures() {
  use crate::{days::DayFile, requests::saved_operation, RequestOperation};

  let (_dir, paths) = store();
  seed(
    &paths,
    &[("first", START, "responses", 200, None, "{}", &decision("allow"))],
  );
  let file = DayFile {
    day: DAY.to_owned(),
    path: paths.requests_dir.join(format!("{DAY}.db")),
  };
  let mut reader = file.open().unwrap().unwrap();
  reader.prepare_body_scan().unwrap();
  assert!(saved_operation(&reader, "first", RequestOperation::Approval)
    .unwrap()
    .is_some());
  let writer = Connection::open(&file.path).unwrap();
  writer.busy_timeout(std::time::Duration::ZERO).unwrap();
  writer
    .execute(
      "INSERT INTO request_connection(request_id, ts) VALUES ('second', ?1)",
      [START + 1],
    )
    .unwrap();
}

#[test]
fn cursor_bounds_the_same_utc_day_and_preserves_attempt_ids() {
  let (_dir, paths) = store();
  let allow = decision("allow");
  let deny = decision("deny");
  seed(
    &paths,
    &[
      ("before", START - 1, "responses", 200, None, "{}", &deny),
      ("after", END, "responses", 200, None, "{}", &deny),
      ("review:1", START, "responses", 200, None, "{}", &allow),
      ("last", END - 1, "responses", 200, None, "{}", &allow),
    ],
  );
  let snapshot = cursor(&paths);
  seed(&paths, &[("review", START, "responses", 200, None, "{}", &deny)]);
  let previous = operation_breakdown(&paths, DAY, &snapshot).unwrap();
  assert_eq!((previous.accepted, previous.rejected), (2, 0));
  let current = operation_breakdown(&paths, DAY, &cursor(&paths)).unwrap();
  assert_eq!((current.accepted, current.rejected), (2, 1));
}

#[test]
fn missing_captures_are_unknown_but_unreadable_archives_return_an_error() {
  let (_dir, paths) = store();
  drop(UsageDb::open(&paths.usage_db).unwrap());
  Connection::open(&paths.usage_db)
    .unwrap()
    .execute(
      "INSERT INTO requests(ts, request_id, endpoint, model, status) VALUES (?1, 'missing', 'responses', ?2, 200)",
      params![START, APPROVAL_MODEL],
    )
    .unwrap();
  let cursor = cursor(&paths);
  assert_eq!(
    operation_breakdown(&paths, DAY, &cursor).unwrap(),
    OperationBreakdown::default()
  );
  assert!(!paths.requests_dir.exists());
  std::fs::create_dir_all(&paths.requests_dir).unwrap();
  std::fs::write(paths.requests_dir.join(format!("{DAY}.db.zstd")), "broken").unwrap();
  assert!(operation_breakdown(&paths, DAY, &cursor).is_err());
}

#[test]
fn validates_day_and_cursor_even_if_storage_is_absent() {
  let (_dir, paths) = store();
  for cursor in ["", "invalid", "-1", "0", "9223372036854775808"] {
    assert!(operation_breakdown(&paths, DAY, cursor).is_err());
  }
  assert!(operation_breakdown(&paths, "2000-02-30", "1").is_err());
}

#[test]
fn legacy_usage_needs_both_id_columns_to_offer_a_breakdown() {
  for column in ["id INTEGER PRIMARY KEY", "request_id TEXT"] {
    let (_dir, paths) = store();
    Connection::open(&paths.usage_db)
      .unwrap()
      .execute_batch(&format!(
        "CREATE TABLE requests (ts, model, endpoint, {column});
       INSERT INTO requests(ts, model, endpoint) VALUES ({START}, '{APPROVAL_MODEL}', 'responses');"
      ))
      .unwrap();
    let day = trends_period(&paths, DAY, 1).unwrap().pop().unwrap();
    assert_eq!(day.approval.unwrap().requests, 1);
    assert!(day.operation_cursor.is_none());
  }
}
