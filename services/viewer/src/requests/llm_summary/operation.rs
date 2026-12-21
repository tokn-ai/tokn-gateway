//! Read only the requested Web commands or the reviewer's decision. Trends
//! never needs the prompt, result list, command text or reviewer rationale.
use super::{capture, ApprovalReview};
use crate::{database::DayConnection, requests::RequestOperation, Result};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SavedOperation {
  Accepted,
  Rejected,
  Web { queries: u64, fetches: u64 },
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
    RequestOperation::Transcription => None,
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
  (queries > 0 || fetches > 0).then_some(SavedOperation::Web { queries, fetches })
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
      Some(SavedOperation::Web { queries: 2, fetches: 4 })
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
