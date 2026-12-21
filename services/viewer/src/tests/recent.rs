use super::support::write_request;
use crate::{recent_requests, requests_in_window};
use tokn_persistence::requests::open_day_db;

const MIDNIGHT: i64 = 946_684_800_000; // 2000-01-01 UTC

#[test]
fn recent_model_indicators_read_independent_metadata_without_bodies() {
  let tmp = tempfile::tempdir().unwrap();
  let conn = open_day_db(&tmp.path().join("2000-01-01.db")).unwrap();
  conn
    .execute_batch(
      r#"
      INSERT INTO request_metadata (request_id, params_json) VALUES
        ('compact', '{"request_classification":{"purpose":"compaction","source":"codex_prompt"},"priority":false}'),
        ('vision', '{"active_image_input":true,"request_classification":{"purpose":"image_understanding","source":"request_field"}}'),
        ('current', '{"active_image_input":true,"image_input":{"user":1,"tool":2}}'),
        ('stale', '{"active_image_input":false,"image_input":{"user":1,"tool":1}}'),
        ('legacy', '{"request_classification":{"purpose":"image_understanding","source":"request_field"}}'),
        ('purpose-only', '{"request_classification":{"purpose":"image_understanding"}}'),
        ('priority', '{"priority":true}'),
        ('unknown', '{"priority":"true","request_classification":{"purpose":"unknown"}}'),
        ('invalid', 'invalid');
      INSERT INTO request_connection (request_id, ts) SELECT request_id, 946684800000 FROM request_metadata;
      "#,
    )
    .unwrap();
  let rows = requests_in_window(tmp.path(), MIDNIGHT, MIDNIGHT, &[]).unwrap();
  let flags = |id: &str| {
    let row = rows.iter().find(|r| r.request_id == id).unwrap();
    (row.compaction, row.active_image_input, row.priority)
  };
  assert_eq!(flags("compact"), (Some(true), false, Some(false)));
  assert_eq!(flags("vision"), (None, true, None));
  assert_eq!(flags("current"), (None, true, None));
  assert_eq!(flags("priority"), (None, false, Some(true)));
  for id in ["stale", "legacy", "purpose-only", "unknown", "invalid"] {
    assert_eq!(flags(id), (None, false, None));
  }
  for row in rows {
    if row.request_id == "current" {
      let counts = row.image_input.unwrap();
      assert_eq!((counts.user, counts.tool), (1, 2));
    } else {
      assert!(row.image_input.is_none());
    }
  }
}

#[test]
fn request_window_only_exposes_recognized_llm_operations() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  let conn = open_day_db(&dir.join("2000-01-01.db")).unwrap();
  conn
    .execute_batch(
      r#"
      INSERT INTO request_connection (request_id, ts, endpoint, status) VALUES
        ('reject', 946684800000, 'messages', 401),
        ('usage', 946684800000, '/private', 200),
        ('inbound', 946684800000, NULL, 200),
        ('replayed', 946684800000, 'responses', 200),
        ('outbound', 946684800000, NULL, 200),
        ('custom', 946684800000, '/private/chat/completions?key=secret', 429),
        ('edit', 946684800000, '/private/images/edits', 200),
        ('generate', 946684800000, NULL, 400),
        ('audio', 946684800000, '/backend-api/transcribe', 200),
        ('audio-url', 946684800000, NULL, 200),
        ('web-url', 946684800000, NULL, 200),
        ('review', 946684800000, 'responses', 200),
        ('other-audio', 946684800000, '/private/backend-api/transcribe', 200),
        ('unrouted-image', 946684800000, '/private/images/edits', 200),
        ('count', 946684800000, '/private/messages/count_tokens', 200),
        ('no-route', 946684800000, NULL, 200),
        ('model-only', 946684800000, NULL, 200);
      INSERT INTO request_metadata (request_id, provider_id, model, usage_json) VALUES
        ('usage', NULL, NULL, '{"kind":"chat","input":23}'),
        ('inbound', 'test', NULL, '{"input_image_tokens":6}'),
        ('outbound', NULL, 'test', 'invalid'),
        ('custom', NULL, 'test', NULL),
        ('edit', NULL, 'gpt-image-2', '{"kind":"responses","total":36,"input_image_tokens":6}'),
        ('generate', 'test', NULL, NULL),
        ('audio', 'test', 'unknown', NULL),
        ('review', 'test', 'codex-auto-review', NULL),
        ('other-audio', 'test', 'unknown', NULL),
        ('count', 'test', 'test', '{"kind":"unknown","input":8}'),
        ('no-route', NULL, ' ', NULL),
        ('model-only', NULL, 'test', NULL);
      INSERT INTO request_metadata (request_id, model, params_json, usage_json) VALUES
        ('replayed', 'test', '{"active_image_input":false}', '{"input_image_tokens":6}');
      INSERT INTO request_downstream (request_id, inbound_req_url) VALUES
        ('inbound', '/private/V1/RESPONSES/?key=secret'),
        ('generate', '/private/images/generations?key=secret'),
        ('audio-url', 'https://example.test/backend-api/transcribe?key=secret'),
        ('web-url', 'https://example.test/backend-api/codex/alpha/search?key=secret'),
        ('count', '/private/messages/count_tokens?path=/messages'),
        ('no-route', '/private/messages');
      INSERT INTO request_upstream (request_id, outbound_req_url) VALUES
        ('other-audio', '/backend-api/transcribe'),
        ('outbound', '/private/responses/compact#secret');
      "#,
    )
    .unwrap();

  let rows = requests_in_window(dir, MIDNIGHT, MIDNIGHT, &[]).unwrap();
  let row = |id: &str| rows.iter().find(|r| r.request_id == id).unwrap();
  assert!(row("reject").failed);
  assert_eq!(row("reject").endpoint.as_deref(), Some("messages"));
  assert_eq!(row("usage").endpoint.as_deref(), Some("chat_completions"));
  assert_eq!(row("usage").input_tokens, Some(23));
  assert_eq!(row("inbound").endpoint.as_deref(), Some("responses"));
  assert!(!row("inbound").active_image_input);
  assert_eq!(row("inbound").input_image_tokens, Some(6));
  assert!(!row("replayed").active_image_input);
  assert_eq!(row("replayed").input_image_tokens, Some(6));
  assert_eq!(row("outbound").endpoint.as_deref(), Some("responses_compact"));
  assert_eq!(row("custom").endpoint.as_deref(), Some("chat_completions"));
  assert_eq!(row("edit").endpoint.as_deref(), Some("images_edits"));
  assert_eq!(row("edit").total_tokens, Some(36));
  assert_eq!(row("edit").input_image_tokens, Some(6));
  assert!(row("edit").active_image_input);
  assert_eq!(row("generate").endpoint.as_deref(), Some("images_generations"));
  assert!(row("generate").failed);
  assert_eq!(row("web-url").endpoint.as_deref(), Some("web"));
  assert_eq!(row("review").endpoint.as_deref(), Some("responses"));
  assert_eq!(row("review").model.as_deref(), Some("codex-auto-review"));
  for id in ["audio", "audio-url"] {
    assert_eq!(row(id).endpoint.as_deref(), Some("transcription"));
    assert_eq!(row(id).total_tokens, None);
    assert!(!row(id).failed);
  }
  for id in ["count", "no-route", "model-only", "unrouted-image", "other-audio"] {
    assert_eq!(row(id).endpoint, None, "{id}");
  }
  let json = serde_json::to_string(&rows).unwrap();
  assert!(!json.contains("private"));
  assert!(!json.contains("secret"));
}

#[test]
fn legacy_recent_requests_infer_operations_without_usage_metadata() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  let conn = rusqlite::Connection::open(dir.join("2000-01-01.db")).unwrap();
  conn
    .execute_batch(tokn_persistence::requests::MIGRATIONS[0].sql)
    .unwrap();
  conn
    .execute_batch(
      "INSERT INTO requests (
         ts, session_id, endpoint, account_id, provider_id, model, initiator, status, stream, latency_ms,
         inbound_req_headers, inbound_req_body, outbound_req_url
       ) VALUES (
         946684800, 'session', '/private', 'account', 'provider', 'test', 'test', 500, 0, 50,
         '{}', '{}', '/private/messages'
       )",
    )
    .unwrap();
  let rows = requests_in_window(dir, MIDNIGHT, MIDNIGHT, &[]).unwrap();
  assert_eq!(rows[0].endpoint.as_deref(), Some("messages"));
  assert_eq!(rows[0].request_id, "legacy:1");
  assert_eq!((rows[0].compaction, rows[0].priority), (None, None));
  assert!(rows[0].failed);
}

#[test]
fn request_window_keeps_all_attempts_including_ties_and_both_boundaries() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  let since = MIDNIGHT - 120_000;
  let now = MIDNIGHT + 180_000;
  assert!(requests_in_window(dir, since, now, &[]).unwrap().is_empty());
  write_request(dir, "1999-12-31", "expired", since - 1, None, None);
  write_request(dir, "1999-12-31", "first", since, None, None);
  write_request(dir, "2000-01-01", "last", now, None, None);
  write_request(dir, "2000-01-01", "future", now + 1, None, None);
  let conn = open_day_db(&dir.join("2000-01-01.db")).unwrap();
  conn
    .execute(
      "WITH RECURSIVE ids(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM ids WHERE n < 550)
       INSERT INTO request_connection (request_id, ts) SELECT 'burst-' || n, ? FROM ids",
      [MIDNIGHT],
    )
    .unwrap();

  let rows = requests_in_window(dir, since, now, &[]).unwrap();
  assert_eq!(rows.len(), 552);
  assert_eq!(rows[0].request_id, "last");
  assert_eq!(rows[1].request_id, "burst-550");
  assert_eq!(rows[550].request_id, "burst-1");
  assert_eq!(rows[551].request_id, "first");
  assert_eq!(rows[551].day, "1999-12-31");
  assert_eq!(rows[551].row_id, 2);
  assert!(requests_in_window(dir, now + 2, now + 3, &[]).unwrap().is_empty());
}

#[test]
fn request_window_looks_up_only_requested_older_times_and_skips_unrelated_days_and_archives() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  let previous = MIDNIGHT - 50;
  let older = MIDNIGHT + 100;
  write_request(dir, "1999-12-31", "previous", previous, None, None);
  write_request(dir, "2000-01-01", "old", older - 1, None, None);
  write_request(dir, "2000-01-01", "slow", older, None, None);
  write_request(dir, "2000-01-01", "new", older + 1, None, None);
  std::fs::write(dir.join("1999-12-30.db"), b"unrelated").unwrap();
  std::fs::write(dir.join("2000-01-02.db.zstd"), b"invalid archive").unwrap();

  let rows = requests_in_window(dir, older + 1, older + 2, &[older, previous, older, older + 1]).unwrap();
  let ids: Vec<_> = rows.iter().map(|r| r.request_id.as_str()).collect();
  assert_eq!(ids, ["new", "slow", "previous"]);
  assert!(
    requests_in_window(dir, MIDNIGHT + 86_400_000, MIDNIGHT + 86_400_500, &[])
      .unwrap()
      .is_empty()
  );
}

#[test]
fn request_window_rounds_legacy_seconds_inward_at_subsecond_bounds() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  let conn = rusqlite::Connection::open(dir.join("2000-01-01.db")).unwrap();
  for migration in &tokn_persistence::requests::MIGRATIONS[..7] {
    conn.execute_batch(migration.sql).unwrap();
  }
  conn
    .execute_batch(
      "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_ts INTEGER NOT NULL);
       INSERT INTO schema_migrations VALUES (7, 'split_requests', 0);
       INSERT INTO request_connection (request_id, ts)
       VALUES ('before', 946684800), ('during', 946684801), ('after', 946684802);",
    )
    .unwrap();
  let rows = requests_in_window(dir, MIDNIGHT + 1, MIDNIGHT + 1_999, &[]).unwrap();
  assert_eq!(rows.len(), 1);
  assert_eq!(rows[0].request_id, "during");
  assert_eq!(rows[0].started_at_ms, MIDNIGHT + 1_000);

  let rows = requests_in_window(
    dir,
    MIDNIGHT + 1_500,
    MIDNIGHT + 1_999,
    &[MIDNIGHT + 999, MIDNIGHT + 1_000],
  )
  .unwrap();
  assert_eq!(rows.len(), 1);
  assert_eq!(rows[0].request_id, "during");
}

#[test]
fn recent_requests_read_metadata_and_sizes_across_midnight_without_restoring_archives() {
  let tmp = tempfile::tempdir().unwrap();
  let dir = tmp.path();
  assert!(recent_requests(dir, 50).unwrap().is_empty());
  std::fs::write(dir.join("2026-07-16.db.zstd"), b"invalid archive").unwrap();
  write_request(dir, "2026-07-14", "older", 1, None, None);
  write_request(dir, "2026-07-15", "a", 2, None, None);
  write_request(dir, "2026-07-15", "b", 2, None, None);
  let conn = open_day_db(&dir.join("2026-07-15.db")).unwrap();
  conn
    .execute_batch(
      r#"
    UPDATE request_connection SET ctx_json = '{"latency_ms":1800}' WHERE request_id = 'a';
    UPDATE request_connection SET ctx_json = 'invalid', status = NULL, endpoint = '/custom?private' WHERE request_id = 'b';
    UPDATE request_downstream SET inbound_req_url = '/custom?private' WHERE request_id = 'b';
    UPDATE request_metadata SET usage_json = '{"input":30,"cache_read":20,"output":10,"total":40}';
    INSERT INTO request_upstream (request_id, outbound_req_body, outbound_resp_status) VALUES ('a', zeroblob(108), 429);
    INSERT INTO body_objects (hash, depth, size, payload) VALUES (zeroblob(32),0,512,zeroblob(512));
    INSERT INTO request_bodies VALUES ('a',3,zeroblob(32),0);
  "#,
    )
    .unwrap();

  let rows = recent_requests(dir, 50).unwrap();
  assert_eq!(rows.len(), 3);
  assert_eq!(rows[0].request_id, "b");
  assert_eq!(rows[0].elapsed_ms, None);
  assert_eq!(rows[0].endpoint, None);
  assert_eq!(rows[1].endpoint.as_deref(), Some("responses"));
  assert_eq!(rows[0].received_bytes, None);
  assert!(!rows[0].failed);
  let row = &rows[1];
  assert_eq!(row.request_id, "a");
  assert!(row.failed);
  assert_eq!(row.status, Some(429));
  assert_eq!(row.sent_bytes, Some(108));
  assert_eq!(row.received_bytes, Some(512));
  assert_eq!(row.elapsed_ms, Some(1800));
  assert_eq!(row.total_tokens, Some(40));
  assert_eq!(row.cached_tokens, Some(20));
  assert_eq!(rows[2].day, "2026-07-14");
  assert_eq!(recent_requests(dir, 1).unwrap().len(), 1);
  assert_eq!(serde_json::to_value(row).unwrap()["row_id"], "1");
}
