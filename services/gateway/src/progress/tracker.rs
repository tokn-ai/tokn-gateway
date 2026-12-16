//! A bounded in-memory projection of the same events used by terminal progress.

use super::{RequestProgress, MAX_RESPONSE_BYTES, RECENT_WINDOW_MS};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use tokn_core::event::{Event, EventHandler};
use tokn_core::request_event::{RecordEvent, RequestEndpoint, RequestEvent, RequestEventPayload, StageEvent};
use tokn_core::usage::Usage;
use tokn_core::util::now_unix_ms;

const MAX_ACTIVE: usize = 128;
const MAX_LABEL_BYTES: usize = 128;

#[derive(Clone, Default)]
pub(crate) struct ProgressTracker(Arc<Mutex<Requests>>);

#[derive(Default)]
struct Requests {
  // The router can record admission before the attempt starts. History pins
  // its timestamp to that first event, including across UTC midnight.
  admitted: HashMap<String, i64>,
  // StreamProgress identifies only the base ID. Attempts run sequentially.
  active: HashMap<String, RequestProgress>,
  completed: HashMap<String, RequestProgress>,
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
      .chain(requests.completed.values().filter(|row| row.started_at_ms <= now))
      .cloned()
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
        if let Some(row) = requests.active.get_mut(request_id) {
          row.received_bytes = row.received_bytes.max(*bytes_streamed);
          merge_usage(row, usage);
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
      Record(RecordEvent::InboundConnection { .. }) => {
        if self.active.contains_key(raw_id) {
          return;
        }
        // Some connections end without dispatching a model request.
        if self.admitted.len() >= MAX_ACTIVE {
          if let Some((oldest, _)) = self.admitted.iter().min_by_key(|(_, ts)| **ts) {
            self.admitted.remove(&oldest.clone());
          }
        }
        self.admitted.insert(id, event.ts);
      }
      Stage(StageEvent::Started { request_endpoint }) => {
        if self.active.len() >= MAX_ACTIVE {
          if let Some((oldest, _)) = self.active.iter().min_by_key(|(_, row)| row.started_at_ms) {
            self.active.remove(&oldest.clone());
          }
        }
        self.forget(&id);
        let started_at_ms = self.admitted.remove(&id).unwrap_or(event.ts);
        self.active.insert(
          raw_id.to_owned(),
          RequestProgress {
            request_id: id,
            started_at_ms,
            active: true,
            endpoint: endpoint(request_endpoint),
            ..Default::default()
          },
        );
      }
      Record(RecordEvent::IngressRejected(rejected)) => {
        self.admitted.remove(&id);
        self.finish(
          RequestProgress {
            request_id: id,
            started_at_ms: rejected.started_ts,
            elapsed_ms: elapsed(rejected.started_ts, event.ts),
            endpoint: endpoint(&rejected.request_endpoint),
            status: Some(rejected.status),
            failed: true,
            ..Default::default()
          },
          event.ts,
        );
      }
      Stage(StageEvent::Completed { success, .. }) => {
        if self.active.get(raw_id).is_some_and(|row| row.request_id == id) {
          let mut row = self.active.remove(raw_id).expect("matching active attempt");
          row.active = false;
          row.failed |= !success || row.status.is_some_and(|status| status >= 400);
          row.elapsed_ms = elapsed(row.started_at_ms, event.ts);
          self.finish(row, event.ts);
        }
      }
      payload => {
        // Usage and transport records may arrive after completion, even when
        // a retry with the same base ID is already running.
        if let Some(row) = self
          .active
          .get_mut(raw_id)
          .filter(|row| row.request_id == id)
          .or_else(|| self.completed.get_mut(&id))
        {
          update(row, payload);
        }
      }
    }
  }

  fn forget(&mut self, id: &str) {
    if let Some(old) = self.completed.remove(id) {
      self.by_start.remove(&(old.started_at_ms, old.request_id));
    }
  }

  fn finish(&mut self, row: RequestProgress, now: i64) {
    self.forget(&row.request_id);
    self.by_start.insert((row.started_at_ms, row.request_id.clone()));
    self.completed.insert(row.request_id.clone(), row);
    self.prune(now);
  }

  fn prune(&mut self, now: i64) {
    let cutoff = now.saturating_sub(RECENT_WINDOW_MS);
    // Even without a monitor, bound inline row storage to a response's
    // worth of memory. All heap-backed labels have separate length limits.
    while self.by_start.first().is_some_and(|(start, _)| {
      *start < cutoff || self.completed.len() * std::mem::size_of::<RequestProgress>() > MAX_RESPONSE_BYTES
    }) {
      let (_, id) = self.by_start.pop_first().expect("nonempty start index");
      self.completed.remove(&id);
    }
  }
}

fn update(row: &mut RequestProgress, payload: &RequestEventPayload) {
  use RequestEventPayload::{Record, Stage};
  match payload {
    Stage(StageEvent::Extract(summary)) => row.model = label(&summary.model),
    Stage(StageEvent::Resolve(summary)) => {
      row.model = row.model.take().or_else(|| label(&summary.model));
      row.account_id = label(&summary.account_id);
      row.provider_id = label(&summary.provider_id);
    }
    Stage(StageEvent::Error { .. }) => row.failed = true,
    Stage(StageEvent::Send(summary)) => row.status = Some(summary.status),
    Stage(StageEvent::ConvertResponse(summary)) => row.status = Some(summary.status),
    Record(RecordEvent::UpstreamReq { body, .. }) => row.sent_bytes = body.len() as u64,
    Record(RecordEvent::UpstreamResp { status, .. }) => row.status = Some(*status),
    Record(RecordEvent::ConvertedBody { body, .. }) => {
      // The final recording can be truncated. It also covers buffered and
      // short responses that finish before the first periodic progress event.
      row.received_bytes = row.received_bytes.max(body.len() as u64);
    }
    Record(RecordEvent::Usage(usage)) => merge_usage(row, usage),
    _ => {}
  }
  if !row.active && row.status.is_some_and(|status| status >= 400) {
    row.failed = true;
  }
}

fn merge_usage(row: &mut RequestProgress, usage: &Usage) {
  row.input_tokens = usage.input_tokens.or(row.input_tokens);
  row.output_tokens = usage.output_tokens.or(row.output_tokens);
  row.cached_tokens = usage.details.cache_read.or(row.cached_tokens);
  row.total_tokens = usage.total_tokens.or(row.total_tokens);
}

fn endpoint(endpoint: &RequestEndpoint) -> Option<String> {
  // A passthrough path can contain arbitrary user data.
  endpoint.resolved().map(|known| known.as_str().to_owned())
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
