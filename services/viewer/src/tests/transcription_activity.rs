use crate::{transcription_activity, TranscriptionActivity};
use rusqlite::params;
use time::macros::date;
use tokn_core::endpoint::TRANSCRIPTION_PATH;
use tokn_maintenance::{archive_requests_once, ArchiveFormat};
use tokn_persistence::requests::open_day_db;

const DAY: &str = "2000-01-01";

#[test]
fn measures_only_completed_codex_transcriptions_without_a_model_or_usage_database() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  let path = dir.join(format!("{DAY}.db"));
  let db = open_day_db(&path).unwrap();
  let insert =
    |id: &str, endpoint: &str, latency: Option<i64>, status: Option<i64>, error: Option<&str>, body: Option<&str>| {
      db.execute(
        "INSERT INTO request_connection(request_id, ts, endpoint, status, request_error, ctx_json)
       VALUES (?1, 946684800000, ?2, ?3, ?4, json_object('latency_ms', ?5))",
        params![id, endpoint, status, error, latency],
      )
      .unwrap();
      db.execute(
        "INSERT INTO request_downstream(request_id, inbound_req_method, inbound_req_url, inbound_resp_body)
       VALUES (?1, 'POST', ?2, ?3)",
        params![id, endpoint, body],
      )
      .unwrap();
    };
  let text = Some(r#"{"text":"sample","asset_pointer":"ignored"}"#);
  insert("spoken", TRANSCRIPTION_PATH, Some(1200), Some(200), None, text);
  insert(
    "inbound",
    "https://example.invalid/backend-api/transcribe?test=1",
    Some(20),
    Some(200),
    None,
    text,
  );
  db.execute(
    "UPDATE request_connection SET endpoint = NULL WHERE request_id = 'inbound'",
    [],
  )
  .unwrap();
  insert(
    "empty",
    TRANSCRIPTION_PATH,
    Some(0),
    Some(200),
    None,
    Some(r#"{"text":" "}"#),
  );
  insert("absent", TRANSCRIPTION_PATH, Some(13), Some(200), None, None);
  insert("invalid", TRANSCRIPTION_PATH, Some(3), Some(200), None, Some("broken"));
  insert("failure", TRANSCRIPTION_PATH, Some(49), Some(429), None, text);
  insert(
    "aborted",
    TRANSCRIPTION_PATH,
    Some(92),
    Some(200),
    Some("cancelled"),
    text,
  );
  insert("receiving", TRANSCRIPTION_PATH, None, Some(200), None, None);
  insert("other", "/backend-api/transcribe/extra", Some(5), Some(200), None, text);
  insert(
    "query",
    "/other?target=/backend-api/transcribe",
    Some(5),
    Some(200),
    None,
    text,
  );
  insert(
    "realtime",
    "/backend-api/codex/realtime/calls",
    Some(5),
    Some(201),
    None,
    text,
  );
  insert("other-api", "/v1/audio/transcriptions", Some(5), Some(200), None, text);
  drop(db);

  let expected = TranscriptionActivity {
    with_text: 2,
    empty: 1,
    unavailable: 2,
    failed: 2,
    latency_ms: vec![0, 3, 13, 20, 49, 92, 1200],
  };
  let check = || {
    let mut result = transcription_activity(dir, DAY).unwrap();
    result.latency_ms.sort_unstable();
    assert_eq!(result, expected);
    assert!(!serde_json::to_string(&result).unwrap().contains("sample"));
  };
  let before = std::fs::read(&path).unwrap();
  check();
  assert_eq!(before, std::fs::read(&path).unwrap());
  assert!(!dir.join("usage.db").exists());
  archive_requests_once(dir, date!(2000 - 01 - 10), 1, ArchiveFormat::Zstd).unwrap();
  check();
  std::fs::remove_file(&path).unwrap();
  check();
  tokn_maintenance::migrate_request_archives(dir, Some("pack.zst"), true).unwrap();
  std::fs::remove_file(path.with_extension("db.zstd")).unwrap();
  check();
}

#[test]
fn one_legacy_row_per_attempt_even_when_request_ids_repeat() {
  let tmp = tempfile::tempdir().unwrap();
  let path = tmp.path().join(format!("{DAY}.db"));
  let db = rusqlite::Connection::open(path).unwrap();
  for migration in &tokn_persistence::requests::MIGRATIONS[..2] {
    db.execute_batch(migration.sql).unwrap();
  }
  db.execute_batch(
    "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, name TEXT, applied_ts INTEGER);
     INSERT INTO schema_migrations VALUES(2, 'legacy', 0);",
  )
  .unwrap();
  for text in ["", "hello"] {
    db.execute(
      "INSERT INTO requests (ts, session_id, endpoint, account_id, provider_id, model, initiator,
       status, stream, latency_ms, inbound_req_headers, inbound_req_body, inbound_resp_body, request_id)
       VALUES (946684800, 'one', ?1, 'test', 'provider', 'unknown', 'user', 200, 0, 10, '{}', '', json_object('text', ?2), 'same')",
      params![TRANSCRIPTION_PATH, text],
    ).unwrap();
  }
  drop(db);
  let result = transcription_activity(tmp.path(), DAY).unwrap();
  assert_eq!((result.with_text, result.empty), (1, 1));
  assert_eq!(result.latency_ms, [10, 10]);
}

#[test]
fn missing_day_is_empty_and_invalid_dates_are_rejected() {
  let tmp = tempfile::tempdir().unwrap();
  assert_eq!(
    transcription_activity(tmp.path(), DAY).unwrap(),
    TranscriptionActivity::default()
  );
  assert!(transcription_activity(tmp.path(), "../2000-01-01").is_err());
  assert!(transcription_activity(tmp.path(), "2000-13-01").is_err());
  assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
  std::fs::write(tmp.path().join(format!("{DAY}.db")), b"broken").unwrap();
  assert!(transcription_activity(tmp.path(), DAY).is_err());
}
