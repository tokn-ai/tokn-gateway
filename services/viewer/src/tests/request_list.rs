use tokn_persistence::requests::open_day_db;

use super::super::{
  list_latest_requests, list_request_url_paths, list_requests, list_sessions, InvalidRequestCursor, RequestCursor,
  RequestListOptions, RequestOperation,
};
use super::support::{request_ids, tempdir, write_request};

#[test]
fn request_summary_decodes_only_recorded_routing_fields() {
  use tokn_core::request_event::RoutingOutcome;
  let dir = tempfile::tempdir().unwrap();
  let day = "2026-07-14";
  for (id, ctx) in [
    ("legacy", r#"{"mode":"switch","route":"old"}"#),
    ("unknown", r#"{"mode":"exact","routing":{"outcome":"future"}}"#),
    ("invalid", "broken"),
    (
      "retry",
      r#"{"mode":"route","profile_id":"p","route_id":"r","attempt":1,"routing":{"outcome":"cooling_down","retry_after_ms":12},"peer_addr":"private"}"#,
    ),
  ] {
    write_request(dir.path(), day, id, 1_784_444_800_000, None, None);
    let conn = open_day_db(&dir.path().join(format!("{day}.db"))).unwrap();
    conn
      .execute(
        "UPDATE request_connection SET ctx_json = ?2 WHERE request_id = ?1",
        [id, ctx],
      )
      .unwrap();
  }
  let page = list_requests(dir.path(), &RequestListOptions::default()).unwrap();
  let history = |id| &page.requests.iter().find(|r| r.request_id == id).unwrap().routing;
  assert_eq!(history("legacy").route_id.as_deref(), Some("old"));
  assert_eq!(history("unknown").mode.as_deref(), Some("exact"));
  assert!(history("invalid").mode.is_none());
  for id in ["invalid", "legacy", "unknown"] {
    assert!(history(id).decision.is_none());
  }
  let retry = history("retry");
  assert_eq!(retry.attempt, Some(1));
  assert_eq!(retry.profile_id.as_deref(), Some("p"));
  assert_eq!(retry.route_id.as_deref(), Some("r"));
  assert_eq!(
    retry.decision,
    Some(RoutingOutcome::CoolingDown {
      retry_after_ms: 12,
      cause: None
    })
  );
  assert!(!serde_json::to_string(&page).unwrap().contains("private"));
}

#[test]
fn request_summaries_read_classification_without_requiring_body_payloads() {
  let dir = tempdir();
  let day = "2026-07-14";
  for request_id in [
    "compaction",
    "vision",
    "normal",
    "unknown-classification",
    "invalid-params",
  ] {
    write_request(&dir, day, request_id, 1_784_444_800_000, None, Some("openai"));
  }
  let conn = open_day_db(&dir.join(format!("{day}.db"))).unwrap();
  for (request_id, params_json) in [
    (
      "compaction",
      r#"{"stream":false,"request_classification":{"purpose":"compaction","source":"codex_prompt"}}"#,
    ),
    (
      "vision",
      r#"{"request_classification":{"purpose":"image_understanding","source":"request_field"}}"#,
    ),
    (
      "unknown-classification",
      r#"{"request_classification":{"purpose":"compaction","source":"future_source"}}"#,
    ),
    ("invalid-params", "invalid json"),
  ] {
    conn
      .execute(
        "UPDATE request_metadata SET params_json = ?2 WHERE request_id = ?1",
        [request_id, params_json],
      )
      .unwrap();
  }
  conn
    .execute("UPDATE request_downstream SET inbound_req_body = NULL", [])
    .unwrap();

  let page = list_requests(
    &dir,
    &RequestListOptions {
      day: Some(day.to_string()),
      ..RequestListOptions::default()
    },
  )
  .unwrap();
  assert_eq!(page.requests.len(), 5);
  for request in page.requests {
    let expected = match request.request_id.as_str() {
      "compaction" => serde_json::json!({"purpose": "compaction", "source": "codex_prompt"}),
      "vision" => serde_json::json!({"purpose": "image_understanding", "source": "request_field"}),
      _ => serde_json::Value::Null,
    };
    assert_eq!(serde_json::to_value(request.request_classification).unwrap(), expected);
  }
}

#[test]
fn operation_filters_combine_with_errors_and_paginate_only_matching_requests() {
  let dir = tempfile::tempdir().unwrap();
  let conn = open_day_db(&dir.path().join("2026-07-14.db")).unwrap();
  conn
    .execute_batch(
      "INSERT INTO request_connection (request_id, ts, endpoint, status) VALUES
       ('review', 1, 'responses', 200),
       ('web', 2, '/backend-api/codex/alpha/search', 200),
       ('review-error', 3, '/v1/responses', 500),
       ('web-error', 4, NULL, 429),
       ('audio', 5, 'transcription', 200),
       ('other-model', 6, 'responses', 200),
       ('compact', 7, 'responses_compact', 400),
       ('query-only', 8, '/status?next=/backend-api/codex/alpha/search', 500);
     INSERT INTO request_metadata (request_id, model) VALUES
       ('review', 'codex-auto-review'), ('review-error', 'codex-auto-review'),
       ('other-model', 'codex-auto-review-preview'), ('compact', 'codex-auto-review');
     INSERT INTO request_downstream (request_id, inbound_req_url) VALUES
       ('web-error', 'https://example.test/backend-api/codex/alpha/search?key=private');
     INSERT INTO request_upstream (request_id, outbound_req_url) VALUES
       ('other-model', '/backend-api/codex/alpha/search');",
    )
    .unwrap();
  for (operation, failed, success) in [
    (RequestOperation::Text, "compact", "other-model"),
    (RequestOperation::Approval, "review-error", "review"),
    (RequestOperation::Web, "web-error", "web"),
  ] {
    let mut options = RequestListOptions {
      day: Some("2026-07-14".into()),
      operation: Some(operation),
      limit: Some(1),
      ..Default::default()
    };
    let page = list_requests(dir.path(), &options).unwrap();
    assert_eq!(request_ids(&page.requests), [failed]);
    options.cursor = Some(RequestCursor::decode(&page.next_cursor.unwrap()).unwrap());
    let page = list_requests(dir.path(), &options).unwrap();
    assert_eq!(request_ids(&page.requests), [success]);
    assert!(page.next_cursor.is_none());
    options.cursor = None;
    options.errors_only = true;
    let page = list_requests(dir.path(), &options).unwrap();
    assert_eq!(request_ids(&page.requests), [failed]);
    assert!(page.next_cursor.is_none());
  }
}

#[test]
fn image_filter_uses_recorded_operations_and_metadata_before_pagination() {
  let dir = tempfile::tempdir().unwrap();
  let day = "2026-07-14";
  let conn = open_day_db(&dir.path().join(format!("{day}.db"))).unwrap();
  conn
    .execute_batch(
      r#"
      INSERT INTO request_connection (request_id, ts, endpoint, status) VALUES
        ('edit', 1, 'images_edits', 400),
        ('generate', 2, 'custom', 200),
        ('variation', 3, '/v1/images/variations', 200),
        ('query-hint', 4, 'unknown', 200),
        ('vision', 5, 'messages', 200),
        ('text', 6, 'responses', 200),
        ('output', 7, 'responses', 200),
        ('input', 7, 'chat_completions', 200),
        ('zero', 8, 'responses', 200),
        ('legacy-vision', 8, 'responses', 200),
        ('purpose-only', 8, 'messages', 200),
        ('replayed', 8, 'responses', 200),
        ('compact', 9, 'responses', 200),
        ('malformed', 10, 'responses', 200),
        ('unrouted', 11, '/v1/images/edits', 200);
      INSERT INTO request_metadata (request_id, model, params_json, usage_json) VALUES
        ('generate', 'model', NULL, NULL),
        ('variation', 'model', NULL, NULL),
        ('query-hint', 'model', NULL, NULL),
        ('vision', 'model', '{"active_image_input":true,"request_classification":{"purpose":"image_understanding","source":"request_field"}}', NULL),
        ('legacy-vision', 'model', '{"request_classification":{"purpose":"image_understanding","source":"request_field"}}', NULL),
        ('purpose-only', 'model', '{"request_classification":{"purpose":"image_understanding"}}', NULL),
        ('replayed', 'model', '{"active_image_input":false}', '{"input_image_tokens":4}'),
        ('text', 'gpt-image-2', '{"tools":["image_generation"]}', '{"input":100}'),
        ('output', 'model', '{"active_image_input":false}', '{"output_image_tokens":5}'),
        ('input', 'model', NULL, '{"input_image_tokens":3}'),
        ('zero', 'model', NULL, '{"input_image_tokens":0,"output_image_tokens":0}'),
        ('compact', 'model', '{"request_classification":{"purpose":"compaction"}}', '{"input_image_tokens":2,"output_image_tokens":1}'),
        ('malformed', 'model', 'not json', '{"input_image_tokens":');
      INSERT INTO request_downstream (request_id, inbound_req_url) VALUES
        ('generate', '/v1/images/generations?size=auto'),
        ('query-hint', '/v1/other?path=/images/generations');
      "#,
    )
    .unwrap();
  let mut options = RequestListOptions {
    day: Some(day.into()),
    limit: Some(2),
    images_only: true,
    ..Default::default()
  };
  for expected in [["output", "variation"], ["generate", "edit"]] {
    let page = list_requests(dir.path(), &options).unwrap();
    assert_eq!(request_ids(&page.requests), expected);
    options.cursor = page
      .next_cursor
      .as_deref()
      .map(|cursor| RequestCursor::decode(cursor).unwrap());
  }
  assert!(options.cursor.is_none());
  options.errors_only = true;
  let errors = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&errors.requests), ["edit"]);
  options.errors_only = false;
  options.has_image_input = true;
  let edits = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&edits.requests), ["variation", "edit"]);
  options.images_only = false;
  let page = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&page.requests), ["vision", "variation"]);
  assert!(page
    .requests
    .iter()
    .all(|r| r.active_image_input && r.image_input.is_none()));
  options.cursor = Some(RequestCursor::decode(&page.next_cursor.unwrap()).unwrap());
  let last = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&last.requests), ["edit"]);
  assert!(last.next_cursor.is_none());
  options.cursor = None;
  options.operation = Some(RequestOperation::Text);
  let text = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&text.requests), ["vision"]);
}

#[test]
fn text_filter_recognizes_routed_paths_and_usage_but_excludes_special_client_operations() {
  let dir = tempfile::tempdir().unwrap();
  let day = "2026-07-14";
  let conn = open_day_db(&dir.path().join(format!("{day}.db"))).unwrap();
  conn
    .execute_batch(
      r#"INSERT INTO request_connection(request_id, ts, endpoint) VALUES
         ('messages', 1, 'messages'), ('chat', 2, 'chat_completions'), ('routed', 3, 'custom'),
         ('usage', 4, NULL), ('unknown', 5, '/status'), ('unrouted', 6, '/v1/responses'),
         ('search', 7, 'responses'), ('audio', 8, 'responses'), ('edit', 9, '/v1/images/edits'),
         ('vision', 10, 'responses'), ('generation', 11, 'messages'), ('compact', 12, 'responses_compact');
       INSERT INTO request_metadata(request_id, provider_id, usage_json) VALUES
         ('routed', 'test', NULL), ('usage', NULL, '{"kind":"responses"}'),
         ('unknown', 'test', '{"total":123}'), ('edit', 'test', '{"kind":"responses"}'),
         ('vision', 'test', '{"input_image_tokens":6}'), ('generation', 'test', '{"output_image_tokens":2}');
       INSERT INTO request_downstream(request_id, inbound_req_url) VALUES
         ('search', '/backend-api/codex/alpha/search'), ('audio', '/backend-api/transcribe');
       INSERT INTO request_upstream(request_id, outbound_req_url) VALUES
         ('routed', '/v1/chat/completions?stream=true');"#,
    )
    .unwrap();
  let mut options = RequestListOptions {
    day: Some(day.into()),
    operation: Some(RequestOperation::Text),
    limit: Some(3),
    ..Default::default()
  };
  let page = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&page.requests), ["compact", "vision", "usage"]);
  assert!(!page.requests[1].active_image_input);
  assert_eq!(page.requests[2].protocol, Some("responses"));
  options.cursor = Some(RequestCursor::decode(&page.next_cursor.unwrap()).unwrap());
  let second = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&second.requests), ["routed", "chat", "messages"]);
  assert_eq!(second.requests[0].protocol, Some("chat_completions"));
  assert_eq!(second.requests[0].endpoint.as_deref(), Some("custom"));
  assert_eq!(second.requests[2].protocol, Some("messages"));
  assert!(second.next_cursor.is_none());
  options.images_only = true;
  options.cursor = None;
  assert!(list_requests(dir.path(), &options).unwrap().requests.is_empty());
}

#[test]
fn text_filter_handles_legacy_days_without_json_metadata() {
  let dir = tempfile::tempdir().unwrap();
  let day = "2026-07-14";
  let conn = rusqlite::Connection::open(dir.path().join(format!("{day}.db"))).unwrap();
  conn
    .execute_batch(tokn_persistence::requests::MIGRATIONS[0].sql)
    .unwrap();
  conn
    .execute_batch(
      "INSERT INTO requests (ts, session_id, endpoint, account_id, provider_id, model, initiator,
                           status, stream, latency_ms, inbound_req_headers, inbound_req_body) VALUES
       (1, 's', '/v1/messages', 'a', 'test', 'model', 'test', 200, 0, 1, '{}', '{}'),
       (2, 's', 'responses', 'a', 'test', 'codex-auto-review', 'test', 200, 0, 1, '{}', '{}'),
       (3, 's', 'images_edits', 'a', 'test', 'model', 'test', 200, 0, 1, '{}', '{}');",
    )
    .unwrap();
  let options = RequestListOptions {
    day: Some(day.into()),
    operation: Some(RequestOperation::Text),
    limit: Some(1),
    ..Default::default()
  };
  let page = list_requests(dir.path(), &options).unwrap();
  assert_eq!(request_ids(&page.requests), ["legacy:1"]);
  assert!(page.next_cursor.is_none());
}

#[test]
fn paginates_a_request_day_without_duplicates_at_equal_timestamps() {
  let dir = tempdir();
  for request_id in ["request-a", "request-b", "request-c", "request-d", "request-e"] {
    write_request(
      &dir,
      "2026-07-14",
      request_id,
      1_784_444_800_000,
      Some("session-1"),
      Some("openai"),
    );
  }

  let mut options = RequestListOptions {
    day: Some("2026-07-14".to_string()),
    limit: Some(2),
    ..RequestListOptions::default()
  };
  let first = list_requests(&dir, &options).unwrap();
  assert_eq!(request_ids(&first.requests), ["request-e", "request-d"]);
  options.cursor = Some(RequestCursor::decode(first.next_cursor.as_deref().unwrap()).unwrap());

  let second = list_requests(&dir, &options).unwrap();
  assert_eq!(request_ids(&second.requests), ["request-c", "request-b"]);
  options.cursor = Some(RequestCursor::decode(second.next_cursor.as_deref().unwrap()).unwrap());

  let third = list_requests(&dir, &options).unwrap();
  assert_eq!(request_ids(&third.requests), ["request-a"]);
  assert!(third.next_cursor.is_none());

  let all_ids = first
    .requests
    .iter()
    .chain(&second.requests)
    .chain(&third.requests)
    .map(|request| request.request_id.as_str())
    .collect::<std::collections::HashSet<_>>();
  assert_eq!(all_ids.len(), 5);
}

#[test]
fn rejects_malformed_request_cursors() {
  for cursor in [
    "",
    "v1.2026-07-14.1784444800000.1",
    "v2.not-a-day.1784444800000.1",
    "v2.2026-07-14.not-a-timestamp.1",
    "v2.2026-07-14.1784444800000.not-a-rowid",
    "v2.2026-07-14.1784444800000",
    "v2.2026-07-14.1784444800000.1.extra",
  ] {
    assert_eq!(RequestCursor::decode(cursor), Err(InvalidRequestCursor));
  }
}

#[test]
fn errors_only_includes_all_split_request_failure_signals() {
  let dir = tempdir();
  for request_id in [
    "healthy",
    "request-error",
    "lifecycle-error",
    "upstream-error",
    "downstream-error",
  ] {
    write_request(
      &dir,
      "2026-07-14",
      request_id,
      1_784_444_800_000,
      Some("session-1"),
      Some("openai"),
    );
  }
  let conn = open_day_db(&dir.join("2026-07-14.db")).unwrap();
  conn
    .execute(
      "UPDATE request_connection SET request_error = 'failed' WHERE request_id = 'request-error'",
      [],
    )
    .unwrap();
  conn
    .execute(
      "UPDATE request_connection SET status = 500 WHERE request_id = 'lifecycle-error'",
      [],
    )
    .unwrap();
  conn
    .execute(
      "INSERT INTO request_upstream (request_id, outbound_resp_status) VALUES ('upstream-error', 502)",
      [],
    )
    .unwrap();
  conn
    .execute(
      "UPDATE request_downstream SET inbound_resp_status = 404 WHERE request_id = 'downstream-error'",
      [],
    )
    .unwrap();

  let page = list_requests(
    &dir,
    &RequestListOptions {
      day: Some("2026-07-14".to_string()),
      errors_only: true,
      ..RequestListOptions::default()
    },
  )
  .unwrap();
  let ids = request_ids(&page.requests)
    .into_iter()
    .collect::<std::collections::HashSet<_>>();
  assert_eq!(ids.len(), 4);
  assert!(ids.contains("request-error"));
  assert!(ids.contains("lifecycle-error"));
  assert!(ids.contains("upstream-error"));
  assert!(ids.contains("downstream-error"));
  assert!(!ids.contains("healthy"));
}

#[test]
fn exact_status_filter_uses_downstream_then_upstream_then_lifecycle_precedence() {
  let dir = tempdir();
  write_request(
    &dir,
    "2026-07-14",
    "request-status",
    1_784_444_800_000,
    Some("session-1"),
    Some("openai"),
  );
  let conn = open_day_db(&dir.join("2026-07-14.db")).unwrap();
  conn
    .execute(
      "UPDATE request_connection SET status = 500 WHERE request_id = 'request-status'",
      [],
    )
    .unwrap();
  conn
    .execute(
      "INSERT INTO request_upstream (request_id, outbound_resp_status) VALUES ('request-status', 502)",
      [],
    )
    .unwrap();
  conn
    .execute(
      "UPDATE request_downstream SET inbound_resp_status = 201 WHERE request_id = 'request-status'",
      [],
    )
    .unwrap();

  let matching = list_requests(
    &dir,
    &RequestListOptions {
      day: Some("2026-07-14".to_string()),
      status: Some(201),
      ..RequestListOptions::default()
    },
  )
  .unwrap();
  assert_eq!(request_ids(&matching.requests), ["request-status"]);
  for shadowed_status in [500, 502] {
    let page = list_requests(
      &dir,
      &RequestListOptions {
        day: Some("2026-07-14".to_string()),
        status: Some(shadowed_status),
        ..RequestListOptions::default()
      },
    )
    .unwrap();
    assert!(page.requests.is_empty());
  }
}

#[test]
fn lists_and_filters_normalized_url_paths_across_raw_url_variants() {
  let dir = tempdir();
  for request_id in ["search-relative", "search-absolute", "responses"] {
    write_request(
      &dir,
      "2026-07-14",
      request_id,
      1_784_444_800_000,
      Some("session-1"),
      Some("openai"),
    );
  }
  let conn = open_day_db(&dir.join("2026-07-14.db")).unwrap();
  conn
    .execute(
      "UPDATE request_downstream SET inbound_req_url = ?2 WHERE request_id = ?1",
      ["search-relative", "/backend-api/codex/alpha/search?client_version=1"],
    )
    .unwrap();
  conn
    .execute(
      "UPDATE request_downstream SET inbound_req_url = ?2 WHERE request_id = ?1",
      [
        "search-absolute",
        "https://chatgpt.com/backend-api/codex/alpha/search?client_version=2",
      ],
    )
    .unwrap();

  let paths = list_request_url_paths(&dir, "2026-07-14").unwrap();
  assert_eq!(paths[0].url_path, "/backend-api/codex/alpha/search");
  assert_eq!(paths[0].request_count, 2);
  assert!(paths
    .iter()
    .any(|path| path.url_path == "/v1/responses" && path.request_count == 1));

  let mut options = RequestListOptions {
    day: Some("2026-07-14".to_string()),
    url_path: Some("/backend-api/codex/alpha/search".to_string()),
    limit: Some(1),
    ..RequestListOptions::default()
  };
  let first = list_requests(&dir, &options).unwrap();
  assert_eq!(first.requests.len(), 1);
  assert!(first.next_cursor.is_some());
  options.cursor = Some(RequestCursor::decode(first.next_cursor.as_deref().unwrap()).unwrap());
  let second = list_requests(&dir, &options).unwrap();
  assert_eq!(second.requests.len(), 1);
  assert!(second.next_cursor.is_none());
  let ids = first
    .requests
    .iter()
    .chain(&second.requests)
    .map(|request| request.request_id.as_str())
    .collect::<std::collections::HashSet<_>>();
  assert_eq!(
    ids,
    std::collections::HashSet::from(["search-relative", "search-absolute"])
  );
}

#[test]
fn aggregate_queries_skip_corrupt_request_day_databases() {
  let dir = tempdir();
  write_request(
    &dir,
    "2026-07-14",
    "request-valid",
    1_784_444_800_000,
    Some("session-valid"),
    Some("openai"),
  );
  std::fs::write(dir.join("2026-07-15.db"), b"not a sqlite database").unwrap();

  let page = list_requests(&dir, &RequestListOptions::default()).unwrap();
  assert_eq!(page.requests.len(), 1);
  assert_eq!(page.requests[0].request_id, "request-valid");

  let sessions = list_sessions(&dir, None).unwrap();
  assert_eq!(sessions.len(), 1);
  assert_eq!(sessions[0].session_id, "session-valid");

  assert!(list_requests(
    &dir,
    &RequestListOptions {
      day: Some("2026-07-15".to_string()),
      ..RequestListOptions::default()
    }
  )
  .is_err());
  assert!(super::super::get_request(&dir, "2026-07-15", "missing", None).is_err());
}

#[test]
fn latest_requests_skip_empty_and_unavailable_days() {
  let dir = tempdir();
  write_request(
    &dir,
    "2026-07-14",
    "request-old",
    1_784_444_800_000,
    Some("session-old"),
    Some("openai"),
  );
  write_request(
    &dir,
    "2026-07-14",
    "request-latest",
    1_784_444_801_000,
    Some("session-old"),
    Some("openai"),
  );
  drop(open_day_db(&dir.join("2026-07-15.db")).unwrap());
  std::fs::write(dir.join("2026-07-16.db"), b"not a sqlite database").unwrap();

  let latest = list_latest_requests(&dir, Some(1), None).unwrap();
  assert_eq!(latest.day.as_deref(), Some("2026-07-14"));
  assert_eq!(latest.requests.len(), 1);
  assert_eq!(latest.requests[0].request_id, "request-latest");
  let cursor = RequestCursor::decode(latest.next_cursor.as_deref().unwrap()).unwrap();
  let next = list_latest_requests(&dir, Some(1), Some(cursor)).unwrap();
  assert_eq!(next.day.as_deref(), Some("2026-07-14"));
  assert_eq!(request_ids(&next.requests), ["request-old"]);
  assert!(next.next_cursor.is_none());
}

#[test]
fn lists_requests_from_only_the_selected_day() {
  let dir = tempdir();
  write_request(
    &dir,
    "2026-07-14",
    "request-old",
    1_784_444_800_000,
    Some("session-old"),
    Some("openai"),
  );
  write_request(
    &dir,
    "2026-07-15",
    "request-new",
    1_784_531_200_000,
    Some("session-new"),
    Some("zai"),
  );

  let page = list_requests(
    &dir,
    &RequestListOptions {
      day: Some("2026-07-14".to_string()),
      ..RequestListOptions::default()
    },
  )
  .unwrap();
  assert_eq!(page.requests.len(), 1);
  assert_eq!(page.requests[0].request_id, "request-old");

  let missing_day_page = list_requests(
    &dir,
    &RequestListOptions {
      day: Some("2026-07-13".to_string()),
      ..RequestListOptions::default()
    },
  )
  .unwrap();
  assert!(missing_day_page.requests.is_empty());
}
