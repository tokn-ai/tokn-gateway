use super::support::write_request;
use crate::recent_requests;
use tokn_persistence::requests::open_day_db;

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
