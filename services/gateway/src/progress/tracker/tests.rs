use super::*;
use tokn_core::request_event::{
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

#[test]
fn progress_distinguishes_retries_and_late_completion_records() {
  let mut tracker = ProgressTracker::default();
  let mut emit = |attempt, ts, payload| tracker.handle(&event("request", attempt, ts, payload));
  emit(
    0,
    97,
    Record(RecordEvent::InboundConnection {
      user: None,
      api_key_id: None,
      local_addr: None,
      peer_addr: None,
      mode: "route".into(),
      method: "requests".into(),
      inbound_method: "POST".into(),
      url: Some("private-url".into()),
    }),
  );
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

  let rows = tracker.snapshot();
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
  let rows = tracker.snapshot();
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
fn buffered_attempts_and_labels_are_bounded() {
  let mut tracker = ProgressTracker::default();
  for i in 0..(MAX_COMPLETED + 1) {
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
  let rows = tracker.snapshot();
  assert_eq!(rows.len(), MAX_COMPLETED + MAX_ACTIVE);
  assert!(rows.iter().all(|row| !row.request_id.ends_with("-0")));
  assert!(rows[..MAX_ACTIVE].iter().all(|row| row.active));
  assert!(rows[MAX_ACTIVE..]
    .iter()
    .all(|row| !row.active && row.failed && row.received_bytes == 2 && row.endpoint.is_none()));
  assert!(label(&"曲".repeat(100)).unwrap().len() <= MAX_LABEL_BYTES);
  assert!(label("unsafe\nlabel").is_none());
}
