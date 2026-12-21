use super::*;
use tokn_core::request_classification::{ImageInputCounts, RequestClassification, RequestClassificationSource};
use tokn_core::request_event::{
  ConvertedRequestSummary, ExtractedSummary,
  RequestEventPayload::{Record, Stage},
  ResolvedSummary,
};
use tokn_core::usage::UsageDetails;
use tokn_core::Endpoint;

fn event(id: &str, attempt: u32, ts: i64, payload: RequestEventPayload) -> Event {
  Event::Requests(RequestEvent {
    request_id: id.into(),
    attempt,
    ts,
    payload,
  })
}

fn started() -> RequestEventPayload {
  Stage(StageEvent::Started {
    request_endpoint: Endpoint::Responses.into(),
  })
}

fn completed(success: bool) -> RequestEventPayload {
  Stage(StageEvent::Completed { success, attempts: 1 })
}

fn passthrough(path: &str) -> RequestEventPayload {
  Stage(StageEvent::Started {
    request_endpoint: RequestEndpoint::custom(path),
  })
}

fn inbound_connection(url: &str) -> RequestEventPayload {
  Record(RecordEvent::InboundConnection {
    user: None,
    api_key_id: None,
    local_addr: None,
    peer_addr: None,
    mode: "route".into(),
    method: "requests".into(),
    inbound_method: "POST".into(),
    url: Some(url.into()),
  })
}

fn resolve(model: &str, provider: &str) -> RequestEventPayload {
  Stage(StageEvent::Resolve(ResolvedSummary {
    agent_id: None,
    model: model.into(),
    resolved_endpoint: None,
    upstream_model: model.into(),
    upstream_endpoint: None,
    account_id: "account".into(),
    provider_id: provider.into(),
  }))
}

#[test]
fn request_purpose_and_priority_are_independent_and_follow_their_own_stages() {
  let mut tracker = ProgressTracker::default();
  let compaction = RequestClassification {
    purpose: RequestPurpose::Compaction,
    source: RequestClassificationSource::RequestField,
  };
  let images = ImageInputCounts { user: 1, tool: 2 };
  for (id, classification, image_input, body, priority) in [
    (
      "compact",
      Some(compaction),
      None,
      serde_json::json!({"service_tier": "flex"}),
      false,
    ),
    ("images", None, Some(images), serde_json::Value::Null, true),
    ("relay", None, None, serde_json::Value::Null, true),
  ] {
    tracker.handle(&event(id, 0, 1, started()));
    let initial = tracker.snapshot_at(1).remove(0);
    let old_worker = serde_json::to_value(&initial).unwrap();
    assert!(old_worker.get("compaction").is_none() && old_worker.get("priority").is_none());
    assert!(old_worker.get("active_image_input").is_none() && old_worker.get("image_input").is_none());
    assert_eq!(serde_json::from_value::<RequestProgress>(old_worker).unwrap(), initial);

    tracker.handle(&event(
      id,
      0,
      2,
      Stage(StageEvent::Extract(ExtractedSummary {
        request_classification: classification,
        image_input,
        model: "sample".into(),
        stream: false,
        agent_id: None,
        session_id: None,
        project_id: None,
        initiator: None,
        header_initiator: None,
        route_mode_hint: None,
        headers: Default::default(),
        raw_body: Default::default(),
        decoded_body: Default::default(),
        body_json: Arc::new(serde_json::Value::Null),
      })),
    ));
    let extracted = tracker.snapshot_at(2).remove(0);
    assert_eq!(extracted.compaction, Some(classification == Some(compaction)));
    assert_eq!(extracted.active_image_input, Some(image_input.is_some()));
    assert_eq!(extracted.image_input, image_input);
    assert_eq!(extracted.priority, None);
    tracker.handle(&event(
      id,
      0,
      3,
      Stage(StageEvent::ConvertRequest(ConvertedRequestSummary {
        upstream_body: Arc::new(body),
        upstream_wire_body: "private-wire".into(),
        debug_outbound_body: r#"{"service_tier":"priority","input":"private"}"#.into(),
        content_encoding: Some("gzip".into()),
      })),
    ));
    assert_eq!(tracker.snapshot_at(3)[0].priority, Some(priority));
    tracker.handle(&event(id, 0, 4, completed(true)));
    tracker.handle(&event(
      id,
      0,
      5,
      Record(RecordEvent::Usage(Usage {
        details: UsageDetails {
          input_image_tokens: Some(42),
          ..Default::default()
        },
        ..Default::default()
      })),
    ));
    let rows = tracker.snapshot_at(5);
    let row = rows.iter().find(|row| row.request_id == id).unwrap();
    assert_eq!(row.input_image_tokens, Some(42));
    assert_eq!(row.compaction, extracted.compaction);
    assert_eq!(row.active_image_input, extracted.active_image_input);
    assert_eq!(row.image_input, extracted.image_input);
    assert_eq!(row.priority, Some(priority));
    assert!(!serde_json::to_string(row).unwrap().contains("private"));
  }
}

#[test]
fn legacy_progress_flags_decode_without_fabricating_image_counts() {
  let mut payload = serde_json::to_value(RequestProgress::default()).unwrap();
  for active in [false, true] {
    payload["image_understanding"] = active.into();
    let row: RequestProgress = serde_json::from_value(payload.clone()).unwrap();
    assert_eq!(row.active_image_input, Some(active));
    assert_eq!(row.image_input, None);
    let wire = serde_json::to_value(row).unwrap();
    assert_eq!(wire["active_image_input"], active);
    assert!(wire.get("image_understanding").is_none());
  }
}

#[test]
fn path_labels_require_route_identity_and_never_expose_urls_or_bodies() {
  let mut tracker = ProgressTracker::default();
  tracker.handle(&event(
    "raw",
    0,
    1,
    passthrough("/private/responses/compact/?key=private"),
  ));
  assert_eq!(tracker.snapshot_at(1)[0].endpoint, None);
  tracker.handle(&event("raw", 0, 2, resolve("", "provider")));
  assert_eq!(tracker.snapshot_at(2)[0].endpoint.as_deref(), Some("responses_compact"));
  tracker.handle(&event("raw", 0, 3, completed(false)));
  tracker.handle(&event("upstream", 0, 4, passthrough("/private")));
  tracker.handle(&event("upstream", 0, 5, resolve("model", "")));
  assert_eq!(tracker.snapshot_at(5)[0].endpoint, None);
  tracker.handle(&event(
    "upstream",
    0,
    6,
    Record(RecordEvent::UpstreamReq {
      method: "POST".into(),
      url: "/private/chat/COMPLETIONS/#private".into(),
      headers: Default::default(),
      body: "private".into(),
    }),
  ));
  let rows = tracker.snapshot_at(6);
  assert_eq!(rows[0].endpoint.as_deref(), Some("chat_completions"));
  assert_eq!(rows[1].endpoint.as_deref(), Some("responses_compact"));
  assert!(rows[1].failed);
  assert!(!serde_json::to_string(&rows).unwrap().contains("private"));
}

#[test]
fn web_progress_keeps_a_safe_label_before_routing_and_after_completion() {
  let url = "https://example.test/backend-api/codex/alpha/search?key=private";
  let mut tracker = ProgressTracker::default();
  tracker.handle(&event("web", 0, 1, inbound_connection(url)));
  tracker.handle(&event("web", 0, 2, passthrough("/private")));
  let active = tracker.snapshot_at(3);
  assert!(active[0].active);
  assert_eq!(active[0].endpoint.as_deref(), Some("web"));
  assert_eq!(active[0].model, None);
  tracker.handle(&event("web", 0, 4, completed(false)));
  let rows = tracker.snapshot_at(5);
  assert!(!rows[0].active);
  assert!(rows[0].failed);
  assert_eq!(rows[0].endpoint.as_deref(), Some("web"));
  assert!(!serde_json::to_string(&rows).unwrap().contains("private"));

  tracker.handle(&event("query", 0, 6, passthrough(url)));
  assert_eq!(tracker.snapshot_at(7)[0].endpoint.as_deref(), Some("web"));
}

#[test]
fn transcription_is_visible_before_routing_and_after_completion_without_exposing_the_upload() {
  let mut tracker = ProgressTracker::default();
  let url = "https://example.test/backend-api/transcribe?key=private";
  tracker.handle(&event("input", 0, 1, passthrough(url)));
  let active = tracker.snapshot_at(1);
  assert!(active[0].active);
  assert_eq!(active[0].endpoint.as_deref(), Some("transcription"));
  assert_eq!(active[0].model, None);
  tracker.handle(&event("input", 0, 2, resolve("unknown", "provider")));
  tracker.handle(&event(
    "input",
    0,
    3,
    Record(RecordEvent::UpstreamReq {
      method: "POST".into(),
      url: url.into(),
      headers: Default::default(),
      body: "private audio".into(),
    }),
  ));
  tracker.handle(&event("input", 0, 101, completed(true)));
  let rows = tracker.snapshot_at(101);
  assert!(!rows[0].active);
  assert_eq!(rows[0].endpoint.as_deref(), Some("transcription"));
  assert_eq!(rows[0].elapsed_ms, 100);
  assert_eq!(rows[0].sent_bytes, 13);
  assert_eq!(rows[0].total_tokens, None);
  assert!(!serde_json::to_string(&rows).unwrap().contains("private"));

  tracker.handle(&event("other", 0, 102, passthrough("/private")));
  tracker.handle(&event("other", 0, 103, resolve("unknown", "provider")));
  tracker.handle(&event(
    "other",
    0,
    104,
    Record(RecordEvent::UpstreamReq {
      method: "POST".into(),
      url: url.into(),
      headers: Default::default(),
      body: Default::default(),
    }),
  ));
  assert_eq!(tracker.snapshot_at(104)[0].endpoint, None);

  tracker.handle(&event("inbound", 0, 105, inbound_connection(url)));
  tracker.handle(&event("inbound", 0, 106, passthrough("/private")));
  assert_eq!(tracker.snapshot_at(106)[0].endpoint.as_deref(), Some("transcription"));
}

#[test]
fn routed_image_requests_keep_their_operation_during_and_after_processing() {
  for (path, operation) in [
    ("/private/images/edits?token=private", "images_edits"),
    ("/private/images/generations", "images_generations"),
    ("/private/images/variations", "images_variations"),
  ] {
    let mut tracker = ProgressTracker::default();
    tracker.handle(&event("image", 0, 1, passthrough(path)));
    assert_eq!(tracker.snapshot_at(1)[0].endpoint, None);
    tracker.handle(&event("image", 0, 2, resolve("image-model", "")));
    assert_eq!(tracker.snapshot_at(2)[0].endpoint.as_deref(), Some(operation));
    tracker.handle(&event("image", 0, 3, completed(true)));
    tracker.handle(&event(
      "image",
      0,
      4,
      Record(RecordEvent::Usage(Usage {
        usage_type: Some(UsageType::Responses),
        total_tokens: Some(23),
        details: UsageDetails {
          input_image_tokens: Some(6),
          ..Default::default()
        },
        ..Default::default()
      })),
    ));
    let rows = tracker.snapshot_at(4);
    assert_eq!(rows[0].endpoint.as_deref(), Some(operation));
    assert_eq!(rows[0].total_tokens, Some(23));
    assert_ne!(rows[0].active_image_input, Some(true));
    assert!(!serde_json::to_string(&rows).unwrap().contains("private"));
  }
}

#[test]
fn image_usage_cannot_identify_the_active_input_without_extraction() {
  for endpoint in ["responses", "chat_completions", "messages"] {
    let mut attempt = Attempt {
      row: RequestProgress {
        endpoint: Some(endpoint.into()),
        ..Default::default()
      },
      ..Default::default()
    };
    let mut usage = Usage::default();
    usage.details.input_image_tokens = Some(0);
    attempt.merge_usage(&usage);
    assert_eq!(attempt.snapshot().active_image_input, None);
    usage.details.input_image_tokens = Some(3);
    usage.details.input_text_tokens = Some(0);
    attempt.merge_usage(&usage);
    assert_eq!(attempt.snapshot().active_image_input, None);
    usage.details.output_image_tokens = Some(16);
    attempt.merge_usage(&usage);
    attempt.merge_usage(&Usage::default());
    assert_eq!(attempt.snapshot().active_image_input, None);
    assert_eq!(attempt.snapshot().input_image_tokens, Some(3));
    assert_eq!(attempt.snapshot().input_text_tokens, Some(0));
    assert_eq!(attempt.snapshot().output_image_tokens, Some(16));
  }
}

#[test]
fn typed_operations_survive_failures_and_usage_can_identify_an_opaque_request() {
  let mut tracker = ProgressTracker::default();
  tracker.handle(&event("typed", 0, 1, started()));
  tracker.handle(&event("typed", 0, 2, completed(false)));
  tracker.handle(&event("opaque", 0, 3, passthrough("/private")));
  tracker.handle(&event("opaque", 0, 4, completed(true)));
  for id in ["typed", "opaque"] {
    tracker.handle(&event(
      id,
      0,
      5,
      Record(RecordEvent::Usage(Usage {
        usage_type: Some(UsageType::Chat),
        ..Default::default()
      })),
    ));
  }
  let rows = tracker.snapshot_at(5);
  assert_eq!(rows[0].endpoint.as_deref(), Some("chat_completions"));
  assert_eq!(rows[1].endpoint.as_deref(), Some("responses"));
  assert!(rows[1].failed);
}

#[test]
fn progress_distinguishes_retries_and_late_completion_records() {
  let mut tracker = ProgressTracker::default();
  let mut emit = |attempt, ts, payload| tracker.handle(&event("request", attempt, ts, payload));
  emit(0, 97, inbound_connection("private-url"));
  emit(0, 100, started());
  emit(
    0,
    120,
    Record(RecordEvent::UpstreamResp {
      status: 429,
      headers: Default::default(),
    }),
  );
  emit(0, 140, completed(true));
  emit(1, 200, started());
  emit(
    0,
    250,
    Record(RecordEvent::Usage(Usage {
      total_tokens: Some(10),
      ..Default::default()
    })),
  );
  emit(
    1,
    260,
    Stage(StageEvent::Resolve(ResolvedSummary {
      agent_id: None,
      model: "sample".into(),
      resolved_endpoint: None,
      upstream_model: "alternate".into(),
      upstream_endpoint: None,
      account_id: "account".into(),
      provider_id: "provider".into(),
    })),
  );
  emit(
    1,
    270,
    Record(RecordEvent::UpstreamReq {
      method: "POST".into(),
      url: "private-url".into(),
      headers: Default::default(),
      body: "private-body".into(),
    }),
  );
  tracker.handle(&Event::StreamProgress {
    request_id: "request".into(),
    model: "sample".into(),
    endpoint: "responses".into(),
    usage: Usage {
      input_tokens: Some(100),
      details: UsageDetails {
        cache_read: Some(70),
        ..Default::default()
      },
      ..Default::default()
    },
    bytes_streamed: 1024,
    chunks: 1,
  });

  let rows = tracker.snapshot_at(300);
  assert_eq!(rows.len(), 2);
  let row = &rows[0];
  assert!(row.active);
  assert_eq!(row.request_id, "request:1");
  assert_eq!(row.endpoint.as_deref(), Some("responses"));
  assert_eq!(row.model.as_deref(), Some("sample"));
  assert_eq!(row.account_id.as_deref(), Some("account"));
  assert_eq!(row.provider_id.as_deref(), Some("provider"));
  assert_eq!(row.sent_bytes, 12);
  assert_eq!(row.received_bytes, 1024);
  assert_eq!(row.total_tokens, None);
  assert!(rows[1].failed);
  assert_eq!(rows[1].started_at_ms, 97);
  assert_eq!(rows[1].elapsed_ms, 43);
  assert_eq!(rows[1].total_tokens, Some(10));

  tracker.handle(&event(
    "request",
    1,
    320,
    Record(RecordEvent::ConvertedBody {
      body: "private-response".into(),
      error: Some("private-error".into()),
    }),
  ));
  tracker.handle(&event("request", 1, 370, completed(true)));
  tracker.handle(&event(
    "request",
    1,
    380,
    Record(RecordEvent::Usage(Usage {
      output_tokens: Some(8),
      total_tokens: Some(108),
      ..Default::default()
    })),
  ));
  let rows = tracker.snapshot_at(380);
  let row = &rows[0];
  assert!(!row.active && !row.failed);
  assert_eq!(row.elapsed_ms, 170);
  assert_eq!(row.received_bytes, 1024);
  assert_eq!(row.input_tokens, Some(100));
  assert_eq!(row.output_tokens, Some(8));
  assert_eq!(row.cached_tokens, Some(70));
  assert_eq!(row.total_tokens, Some(108));
  assert!(!serde_json::to_string(&rows).unwrap().contains("private"));
}

#[test]
fn five_minute_window_uses_start_time_and_keeps_active_attempts() {
  let mut tracker = ProgressTracker::default();
  let now = 1_000_000;
  let cutoff = now - 300_000;
  for (id, ts) in [
    ("stream", 10),
    ("old", cutoff - 1),
    ("boundary", cutoff),
    ("fresh", now),
  ] {
    tracker.handle(&event(id, 0, ts, started()));
  }
  for id in ["fresh", "boundary", "old"] {
    tracker.handle(&event(id, 0, now, completed(true)));
  }
  let rows = tracker.snapshot_at(now);
  assert_eq!(
    rows.iter().map(|row| row.request_id.as_str()).collect::<Vec<_>>(),
    ["stream", "fresh", "boundary"]
  );
  assert_eq!(rows[0].elapsed_ms, now as u64 - 10);
  // Expiry also happens when no new attempts have arrived.
  assert_eq!(tracker.snapshot_at(now + 1).len(), 2);
  assert_eq!(tracker.snapshot_at(now + 300_001).len(), 1);
  tracker.handle(&event("stream", 0, now + 300_002, completed(true)));
  assert!(tracker.snapshot_at(now + 300_002).is_empty());
}

#[test]
fn recent_attempts_can_exceed_fifty_while_active_rows_and_labels_are_bounded() {
  let mut tracker = ProgressTracker::default();
  let recent = 75;
  for i in 0..recent {
    let id = format!("complete-{i}");
    tracker.handle(&event(
      &id,
      0,
      i as i64,
      Stage(StageEvent::Started {
        request_endpoint: RequestEndpoint::custom("/private"),
      }),
    ));
    tracker.handle(&event(
      &id,
      0,
      i as i64,
      Record(RecordEvent::ConvertedBody {
        body: "ok".into(),
        error: None,
      }),
    ));
    tracker.handle(&event(&id, 0, i as i64, completed(false)));
  }
  for i in 0..(MAX_ACTIVE + 1) {
    tracker.handle(&event(&format!("active-{i}"), 0, i as i64, started()));
  }
  tracker.handle(&event(&"x".repeat(MAX_LABEL_BYTES + 1), 0, 1000, started()));
  let rows = tracker.snapshot_at(1000);
  assert_eq!(rows.len(), recent + MAX_ACTIVE);
  assert!(rows.iter().all(|row| row.request_id != "active-0"));
  assert!(rows[..MAX_ACTIVE].iter().all(|row| row.active));
  assert!(rows[MAX_ACTIVE..]
    .iter()
    .all(|row| !row.active && row.failed && row.received_bytes == 2 && row.endpoint.is_none()));
  assert!(label(&"曲".repeat(100)).unwrap().len() <= MAX_LABEL_BYTES);
  assert!(label("unsafe\nlabel").is_none());
}

#[test]
fn busy_snapshot_keeps_all_tracked_active_rows_and_the_newest_completions_that_fit() {
  let mut tracker = ProgressTracker::default();
  let now = 10_000;
  for ts in 1..=now {
    let id = format!("request-{ts}");
    tracker.handle(&event(&id, 0, ts, started()));
    tracker.handle(&event(&id, 0, ts, completed(true)));
  }
  let escaped = "\"".repeat(MAX_LABEL_BYTES);
  for i in 0..MAX_ACTIVE {
    let id = format!("{i:03}{}", &escaped[3..]);
    tracker.handle(&event(&id, 0, 0, started()));
    tracker.handle(&event(
      &id,
      0,
      1,
      Stage(StageEvent::Resolve(ResolvedSummary {
        agent_id: None,
        model: escaped.as_str().into(),
        resolved_endpoint: None,
        upstream_model: escaped.as_str().into(),
        upstream_endpoint: None,
        account_id: escaped.as_str().into(),
        provider_id: escaped.as_str().into(),
      })),
    ));
  }
  let mut rows = tracker.snapshot_at(now);
  assert!(rows[..MAX_ACTIVE].iter().all(|row| row.active));
  assert_eq!(rows[MAX_ACTIVE].started_at_ms, now);
  assert!(rows[MAX_ACTIVE..]
    .windows(2)
    .all(|pair| pair[0].started_at_ms == pair[1].started_at_ms + 1));
  assert!(serde_json::to_vec(&rows).unwrap().len() <= MAX_RESPONSE_BYTES);
  let requests = tracker.0.lock().unwrap();
  assert_eq!(requests.by_start.len(), requests.completed.len());
  assert!(requests.completed.len() < now as usize);
  let next = rows.last().unwrap().started_at_ms - 1;
  rows.push(requests.completed[&format!("request-{next}")].snapshot());
  assert!(serde_json::to_vec(&rows).unwrap().len() > MAX_RESPONSE_BYTES);
}
