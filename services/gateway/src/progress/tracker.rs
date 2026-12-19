//! A bounded in-memory projection of the same events used by terminal progress.

use super::{RequestProgress, MAX_RESPONSE_BYTES, RECENT_WINDOW_MS};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use tokn_core::endpoint::{is_transcription, llm_operation, llm_path_hint};
use tokn_core::event::{Event, EventHandler};
use tokn_core::request_classification::{has_image_input_usage, RequestPurpose};
use tokn_core::request_event::{RecordEvent, RequestEndpoint, RequestEvent, RequestEventPayload, StageEvent};
use tokn_core::usage::{Usage, UsageType};
use tokn_core::util::now_unix_ms;

const MAX_ACTIVE: usize = 128;
const MAX_LABEL_BYTES: usize = 128;

#[derive(Clone, Default)]
pub(crate) struct ProgressTracker(Arc<Mutex<Requests>>);

struct Admission {
  started_at_ms: i64,
  path_hint: Option<&'static str>,
}

#[derive(Default)]
struct Attempt {
  row: RequestProgress,
  // A path can arrive before route identity. Keep only an allowlisted hint.
  path_hint: Option<&'static str>,
  // Usage can arrive before or after routing. Keep it separate from the
  // typed endpoint so it never replaces a routed image operation.
  usage_kind: Option<UsageType>,
}

impl Attempt {
  fn snapshot(&self) -> RequestProgress {
    let mut row = self.row.clone();
    let routed = [row.model.as_deref(), row.provider_id.as_deref()]
      .into_iter()
      .flatten()
      .any(|value| !value.trim().is_empty());
    if row.endpoint.is_none() {
      let operation = self.path_hint.filter(|&hint| routed || hint == "transcription");
      row.endpoint =
        llm_operation(operation, self.usage_kind.map(UsageType::as_str), false, None, None).map(str::to_owned);
    }
    if row.compaction != Some(true) && has_image_input_usage(row.endpoint.as_deref(), row.input_image_tokens) {
      row.image_understanding = Some(true);
    }
    row
  }

  fn merge_usage(&mut self, usage: &Usage) {
    self.usage_kind = self.usage_kind.or(usage.usage_type);
    let row = &mut self.row;
    row.input_image_tokens = usage.details.input_image_tokens.or(row.input_image_tokens);
    row.output_image_tokens = usage.details.output_image_tokens.or(row.output_image_tokens);
    row.input_text_tokens = usage.details.input_text_tokens.or(row.input_text_tokens);
    row.output_text_tokens = usage.details.output_text_tokens.or(row.output_text_tokens);
    row.input_tokens = usage.input_tokens.or(row.input_tokens);
    row.output_tokens = usage.output_tokens.or(row.output_tokens);
    row.cached_tokens = usage.details.cache_read.or(row.cached_tokens);
    row.total_tokens = usage.total_tokens.or(row.total_tokens);
  }
}

#[derive(Default)]
struct Requests {
  // The router can record admission before the attempt starts. History pins
  // its timestamp to that first event, including across UTC midnight.
  admitted: HashMap<String, Admission>,
  // StreamProgress identifies only the base ID. Attempts run sequentially.
  active: HashMap<String, Attempt>,
  completed: HashMap<String, Attempt>,
  // Starts can be out of completion order. Use a separate index for expiry
  // so late usage events can still update an attempt by ID in constant time.
  by_start: BTreeSet<(i64, String)>,
}

impl ProgressTracker {
  pub(crate) fn snapshot(&self) -> Vec<RequestProgress> {
    self.snapshot_at(now_unix_ms())
  }

  fn snapshot_at(&self, now: i64) -> Vec<RequestProgress> {
    let mut requests = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    requests.prune(now);
    let mut rows: Vec<_> = requests
      .active
      .values()
      .chain(
        requests
          .completed
          .values()
          .filter(|attempt| attempt.row.started_at_ms <= now),
      )
      .map(Attempt::snapshot)
      .collect();
    drop(requests);
    for row in rows.iter_mut().filter(|row| row.active) {
      row.elapsed_ms = elapsed(row.started_at_ms, now);
    }
    rows.sort_unstable_by(|a, b| {
      (b.active, b.started_at_ms, &b.request_id).cmp(&(a.active, a.started_at_ms, &a.request_id))
    });
    fit_response(&mut rows);
    rows
  }
}

// Axum encodes a compact JSON array. Keep active rows first and fill the
// remaining wire budget with the newest completions. Do this outside the
// event lock and only when a monitor is reading the worker.
fn fit_response(rows: &mut Vec<RequestProgress>) {
  let mut buffer = Vec::new();
  let mut bytes = 1; // '[' plus a comma or closing ']' for every row
  for (i, row) in rows.iter().enumerate() {
    buffer.clear();
    serde_json::to_writer(&mut buffer, row).expect("request progress serializes to JSON");
    bytes += buffer.len() + 1;
    if bytes > MAX_RESPONSE_BYTES {
      rows.truncate(i);
      break;
    }
  }
}

impl EventHandler for ProgressTracker {
  fn handle(&mut self, event: &Event) {
    let mut requests = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match event {
      Event::Requests(event) => requests.observe(event),
      Event::StreamProgress {
        request_id,
        bytes_streamed,
        usage,
        ..
      } => {
        if let Some(attempt) = requests.active.get_mut(request_id) {
          let row = &mut attempt.row;
          row.received_bytes = row.received_bytes.max(*bytes_streamed);
          attempt.merge_usage(usage);
        }
      }
      _ => {}
    }
  }
}

impl Requests {
  fn observe(&mut self, event: &RequestEvent) {
    use RequestEventPayload::{Record, Stage};
    let raw_id = event.request_id.as_str();
    // Client-supplied IDs must remain exact for history lookup. Skip oversized
    // or non-printable IDs instead of truncating them into another request.
    if raw_id.is_empty() || raw_id.len() > MAX_LABEL_BYTES || raw_id.chars().any(char::is_control) {
      return;
    }
    let id = if event.attempt == 0 {
      raw_id.to_owned()
    } else {
      format!("{raw_id}:{}", event.attempt)
    };
    match &event.payload {
      Record(RecordEvent::InboundConnection { url, .. }) => {
        let path_hint = url.as_deref().and_then(|url| {
          if is_transcription(url) {
            Some("transcription")
          } else {
            llm_path_hint(url)
          }
        });
        if let Some(attempt) = self.active.get_mut(raw_id) {
          if attempt.row.request_id == id {
            attempt.path_hint = attempt.path_hint.or(path_hint);
          }
          return;
        }
        // Some connections end without dispatching a model request.
        if self.admitted.len() >= MAX_ACTIVE {
          if let Some((oldest, _)) = self
            .admitted
            .iter()
            .min_by_key(|(_, admission)| admission.started_at_ms)
          {
            self.admitted.remove(&oldest.clone());
          }
        }
        self.admitted.insert(
          id,
          Admission {
            started_at_ms: event.ts,
            path_hint,
          },
        );
      }
      Stage(StageEvent::Started { request_endpoint }) => {
        if self.active.len() >= MAX_ACTIVE {
          if let Some((oldest, _)) = self.active.iter().min_by_key(|(_, attempt)| attempt.row.started_at_ms) {
            self.active.remove(&oldest.clone());
          }
        }
        self.forget(&id);
        let admission = self.admitted.remove(&id);
        let started_at_ms = admission.as_ref().map_or(event.ts, |entry| entry.started_at_ms);
        let path_hint =
          llm_path_hint(request_endpoint.as_str()).or_else(|| admission.and_then(|entry| entry.path_hint));
        self.active.insert(
          raw_id.to_owned(),
          Attempt {
            path_hint,
            row: RequestProgress {
              request_id: id,
              started_at_ms,
              active: true,
              endpoint: endpoint(request_endpoint),
              ..Default::default()
            },
            ..Default::default()
          },
        );
      }
      Record(RecordEvent::IngressRejected(rejected)) => {
        self.admitted.remove(&id);
        self.finish(
          Attempt {
            row: RequestProgress {
              request_id: id,
              started_at_ms: rejected.started_ts,
              elapsed_ms: elapsed(rejected.started_ts, event.ts),
              endpoint: endpoint(&rejected.request_endpoint),
              status: Some(rejected.status),
              failed: true,
              ..Default::default()
            },
            ..Default::default()
          },
          event.ts,
        );
      }
      Stage(StageEvent::Completed { success, .. }) => {
        if self
          .active
          .get(raw_id)
          .is_some_and(|attempt| attempt.row.request_id == id)
        {
          let mut attempt = self.active.remove(raw_id).expect("matching active attempt");
          let row = &mut attempt.row;
          row.active = false;
          row.failed |= !success || row.status.is_some_and(|status| status >= 400);
          row.elapsed_ms = elapsed(row.started_at_ms, event.ts);
          self.finish(attempt, event.ts);
        }
      }
      payload => {
        // Usage and transport records may arrive after completion, even when
        // a retry with the same base ID is already running.
        if let Some(attempt) = self
          .active
          .get_mut(raw_id)
          .filter(|attempt| attempt.row.request_id == id)
          .or_else(|| self.completed.get_mut(&id))
        {
          update(attempt, payload);
        }
      }
    }
  }

  fn forget(&mut self, id: &str) {
    if let Some(old) = self.completed.remove(id) {
      self.by_start.remove(&(old.row.started_at_ms, old.row.request_id));
    }
  }

  fn finish(&mut self, attempt: Attempt, now: i64) {
    let row = &attempt.row;
    self.forget(&row.request_id);
    self.by_start.insert((row.started_at_ms, row.request_id.clone()));
    self.completed.insert(row.request_id.clone(), attempt);
    self.prune(now);
  }

  fn prune(&mut self, now: i64) {
    let cutoff = now.saturating_sub(RECENT_WINDOW_MS);
    // Even without a monitor, bound inline row storage to a response's
    // worth of memory. All heap-backed labels have separate length limits.
    while self.by_start.first().is_some_and(|(start, _)| {
      *start < cutoff || self.completed.len() * std::mem::size_of::<Attempt>() > MAX_RESPONSE_BYTES
    }) {
      let (_, id) = self.by_start.pop_first().expect("nonempty start index");
      self.completed.remove(&id);
    }
  }
}

fn update(attempt: &mut Attempt, payload: &RequestEventPayload) {
  use RequestEventPayload::{Record, Stage};
  let row = &mut attempt.row;
  match payload {
    Stage(StageEvent::Extract(summary)) => {
      row.model = label(&summary.model);
      let purpose = summary
        .request_classification
        .map(|classification| classification.purpose);
      row.compaction = Some(purpose == Some(RequestPurpose::Compaction));
      row.image_understanding = Some(purpose == Some(RequestPurpose::ImageUnderstanding));
    }
    Stage(StageEvent::ConvertRequest(summary)) => row.priority = Some(summary.is_priority()),
    Stage(StageEvent::Resolve(summary)) => {
      row.model = row.model.take().or_else(|| label(&summary.model));
      row.account_id = label(&summary.account_id);
      row.provider_id = label(&summary.provider_id);
    }
    Stage(StageEvent::Error { .. }) => row.failed = true,
    Stage(StageEvent::Send(summary)) => row.status = Some(summary.status),
    Stage(StageEvent::ConvertResponse(summary)) => row.status = Some(summary.status),
    Record(RecordEvent::UpstreamReq { url, body, .. }) => {
      attempt.path_hint = attempt.path_hint.or_else(|| llm_path_hint(url));
      row.sent_bytes = body.len() as u64;
    }
    Record(RecordEvent::UpstreamResp { status, .. }) => row.status = Some(*status),
    Record(RecordEvent::ConvertedBody { body, .. }) => {
      // The final recording can be truncated. It also covers buffered and
      // short responses that finish before the first periodic progress event.
      row.received_bytes = row.received_bytes.max(body.len() as u64);
    }
    Record(RecordEvent::Usage(usage)) => attempt.merge_usage(usage),
    _ => {}
  }
  if !attempt.row.active && attempt.row.status.is_some_and(|status| status >= 400) {
    attempt.row.failed = true;
  }
}

fn endpoint(endpoint: &RequestEndpoint) -> Option<String> {
  // A passthrough path can contain arbitrary user data.
  llm_operation(Some(endpoint.as_str()), None, false, None, None).map(str::to_owned)
}

fn label(value: &str) -> Option<String> {
  let value = &value[..value.floor_char_boundary(MAX_LABEL_BYTES)];
  (!value.is_empty() && !value.chars().any(char::is_control)).then(|| value.to_owned())
}

fn elapsed(started: i64, now: i64) -> u64 {
  now.saturating_sub(started).max(0) as u64
}

#[cfg(test)]
mod tests;
