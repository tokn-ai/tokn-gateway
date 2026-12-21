//! Read only the requested Web commands or the reviewer's decision. Trends
//! never needs the prompt, result list, command text or reviewer rationale.
use super::{capture, ApprovalReview};
use crate::{database::DayConnection, days::DayFile, requests::RequestOperation, schema::RequestSchema, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WebActions {
  pub queries: u64,
  pub fetches: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SavedOperation {
  Accepted,
  Rejected,
  Web(WebActions),
}

pub(crate) fn operation_store(requests_dir: &Path, day: &str) -> Result<Option<DayConnection>> {
  if !crate::is_valid_request_day(day) {
    return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid UTC day").into());
  }
  let file = DayFile {
    day: day.to_owned(),
    path: requests_dir.join(format!("{day}.db")),
  };
  let Some(mut conn) = file.open()? else { return Ok(None) };
  if !RequestSchema::read(&conn)?.has_request_id() {
    return Ok(None);
  }
  conn.prepare_body_scan()?;
  Ok(Some(conn))
}

/// Resolve a page of Web labels after the request list is visible. The
/// newest-first list is scanned in reverse to reuse earlier body data.
/// Missing or ambiguous recordings keep the generic Web label.
pub fn get_web_actions(requests_dir: &Path, day: &str, request_ids: &[String]) -> Result<BTreeMap<String, WebActions>> {
  let mut results = BTreeMap::new();
  let Some(conn) = operation_store(requests_dir, day)? else {
    return Ok(results);
  };
  for id in request_ids.iter().rev() {
    if let Some(SavedOperation::Web(actions)) = saved_operation(&conn, id, RequestOperation::Web)? {
      results.insert(id.clone(), actions);
    }
  }
  Ok(results)
}

pub(crate) fn saved_operation(
  conn: &DayConnection,
  id: &str,
  operation: RequestOperation,
) -> Result<Option<SavedOperation>> {
  let Some(capture) = capture::operation_body(conn, id, operation)? else {
    return Ok(None);
  };
  let Ok(bytes) = capture.json_or_stream_bytes() else {
    return Ok(None);
  };
  Ok(match operation {
    RequestOperation::Web => web_actions(&bytes),
    RequestOperation::Approval => approval_decision(&bytes),
    RequestOperation::Transcription | RequestOperation::Text => None,
  })
}

fn approval_decision(bytes: &[u8]) -> Option<SavedOperation> {
  let mut review = ApprovalReview::default();
  if bytes.trim_ascii_start().starts_with(b"{") {
    review.collect_response(&serde_json::from_slice(bytes).ok()?);
  } else {
    review.collect_stream(std::str::from_utf8(bytes).ok()?, None);
  }
  match review.outcome.as_deref()? {
    "allow" => Some(SavedOperation::Accepted),
    "deny" => Some(SavedOperation::Rejected),
    _ => None,
  }
}

fn web_actions(bytes: &[u8]) -> Option<SavedOperation> {
  // Only the top-level commands are active. Skip the potentially large input
  // entirely, including any tool definitions and commands from earlier turns.
  #[derive(Deserialize)]
  struct WebRequest {
    commands: Value,
  }
  // Serde also accepts positional arrays for derived structs.
  if !bytes.trim_ascii_start().starts_with(b"{") {
    return None;
  }
  let WebRequest { commands } = serde_json::from_slice(bytes).ok()?;
  let actions = |name: &str| commands[name].as_array().into_iter().flatten();
  let has_text = |field: &Value| field.as_str().is_some_and(|s| !s.is_empty());
  // Keep validation in sync with the individual actions shown in Investigate.
  let queries = actions("search_query").filter(|item| has_text(&item["q"])).count() as u64;
  let fetches = ["open", "click", "find"]
    .into_iter()
    .map(|kind| {
      actions(kind)
        .filter(|item| {
          has_text(&item["ref_id"])
            && match kind {
              "click" => item["id"].is_number(),
              "find" => has_text(&item["pattern"]),
              _ => true,
            }
        })
        .count() as u64
    })
    .sum();
  (queries > 0 || fetches > 0).then_some(SavedOperation::Web(WebActions { queries, fetches }))
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn counts_each_valid_query_and_fetch_in_a_mixed_call() {
    let request = json!({
      "commands": {
        "search_query": [{"q":"one"}, {"q":"two"}, {"q":""}, {"q":42}],
        "open": [{"ref_id":"page"}, {"ref_id":""}],
        "click": [{"ref_id":"page","id":0}, {"ref_id":"page","id":"0"}],
        "find": [{"ref_id":"page","pattern":"a"}, {"ref_id":"page","pattern":"b"}, {"ref_id":"page"}],
        "response_length": "short"
      },
      "input": [{"commands":{"search_query":[{"q":"previous"}]}}]
    });
    assert_eq!(
      web_actions(&serde_json::to_vec(&request).unwrap()),
      Some(SavedOperation::Web(WebActions { queries: 2, fetches: 4 }))
    );
    for body in [
      "invalid",
      r#"[{"open":[{"ref_id":"page"}]}]"#,
      r#"{"input":[{"commands":{"open":[{"ref_id":"page"}]}}]}"#,
      r#"{"commands":{"click":[{"id":1}],"search_query":{},"find":[]}}"#,
    ] {
      assert_eq!(web_actions(body.as_bytes()), None);
    }
  }

  #[test]
  fn approval_uses_the_final_structured_decision_once() {
    let message = |outcome| {
      json!({
        "type":"message", "role":"assistant",
        "content":[{"type":"output_text","text":json!({"outcome":outcome}).to_string()}]
      })
    };
    let response = json!({"output":[message("deny")]});
    assert_eq!(
      approval_decision(response.to_string().as_bytes()),
      Some(SavedOperation::Rejected)
    );
    let done = json!({"type":"response.output_item.done","item":message("allow")});
    let completed = json!({"type":"response.completed","response":response});
    let stream = format!("data: {done}\n\n");
    assert_eq!(approval_decision(stream.as_bytes()), Some(SavedOperation::Accepted));
    for event in ["response.failed", "error", "response.incomplete"] {
      let event = json!({"type":event});
      assert_eq!(approval_decision(format!("{stream}data: {event}\n").as_bytes()), None);
    }
    assert_eq!(
      approval_decision(format!("{stream}data: {completed}\n\ndata: [DONE]\n").as_bytes()),
      Some(SavedOperation::Rejected)
    );
    assert_eq!(approval_decision(br#"{"outcome":"allow"}"#), None);
  }
}
