//! Extract only the planned action and the reviewer's final structured reply.
//! The surrounding transcript can contain earlier actions and decisions.
use serde::Serialize;
use serde_json::Value;

use super::{response_events, truncate_text, ResponseOutput};

const MAX_REVIEW_CHARS: usize = 2_048;
const START: &str = ">>> APPROVAL REQUEST START";
const END: &str = ">>> APPROVAL REQUEST END";
const ACTION: &str = "Planned action JSON:";

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ApprovalReview {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub action: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub justification: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub outcome: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub risk_level: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub user_authorization: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub rationale: Option<String>,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub truncated: bool,
}

impl ApprovalReview {
  pub(super) fn collect_request(&mut self, request: &Value) {
    let Some(plan) = planned_action(&request["input"]) else {
      return;
    };
    let (action, truncated) = match &plan["command"] {
      Value::String(command) if !command.trim().is_empty() => truncate_text(command, MAX_REVIEW_CHARS),
      // Preserve argument boundaries without inventing shell quoting.
      Value::Array(args) if !args.is_empty() && args.iter().all(Value::is_string) => {
        truncate_text(&plan["command"].to_string(), MAX_REVIEW_CHARS)
      }
      _ => return,
    };
    self.action = Some(action);
    self.truncated |= truncated;
    if let Some(text) = plan["justification"].as_str().filter(|s| !s.trim().is_empty()) {
      let (justification, truncated) = truncate_text(text, MAX_REVIEW_CHARS);
      self.justification = Some(justification);
      self.truncated |= truncated;
    }
  }

  pub(super) fn collect_response(&mut self, response: &Value) {
    if completed(response) {
      if let Some(item) = response["output"].as_array().and_then(|items| items.last()) {
        self.collect_decision(item);
      }
    }
  }

  pub(super) fn collect_stream(&mut self, text: &str, indexed: Option<&ResponseOutput>) {
    // A terminal event supersedes all earlier items. Scanning from the end
    // lets Trends skip deltas and intermediate reasoning on complete streams.
    for event in response_events(text).rev() {
      match event["type"].as_str() {
        Some("response.completed") => return self.collect_response(&event["response"]),
        Some("response.failed" | "response.incomplete" | "error") => return,
        _ => {}
      }
    }
    // A capture can end after output_item.done. Reuse the items indexed by
    // Investigate or, for Trends, index them only when this fallback is needed.
    let mut fallback = ResponseOutput::default();
    let output = indexed.unwrap_or_else(|| {
      for event in response_events(text).filter(|event| event["type"] == "response.output_item.done") {
        fallback.record_done(event);
      }
      &fallback
    });
    if let Some(item) = output.items.values().next_back() {
      self.collect_decision(item);
    }
  }

  pub(super) fn collect_decision(&mut self, item: &Value) {
    if item["role"] != "assistant"
      || item["type"] != "message"
      || item["phase"].as_str().is_some_and(|phase| phase != "final_answer")
      || !completed(item)
    {
      return;
    }
    let Some([part]) = item["content"].as_array().map(Vec::as_slice) else {
      return;
    };
    if part["type"] != "output_text" {
      return;
    }
    let Some(reply) = part["text"]
      .as_str()
      .and_then(|s| serde_json::from_str::<Value>(s).ok())
    else {
      return;
    };
    let Some(outcome @ ("allow" | "deny")) = reply["outcome"].as_str() else {
      return;
    };
    self.outcome = Some(outcome.to_owned());
    self.risk_level = reply["risk_level"]
      .as_str()
      .filter(|level| matches!(*level, "low" | "medium" | "high" | "critical"))
      .map(str::to_owned);
    self.user_authorization = reply["user_authorization"]
      .as_str()
      .filter(|level| matches!(*level, "unknown" | "low" | "medium" | "high"))
      .map(str::to_owned);
    if let Some(text) = reply["rationale"].as_str().filter(|s| !s.trim().is_empty()) {
      let (rationale, truncated) = truncate_text(text, MAX_REVIEW_CHARS);
      self.rationale = Some(rationale);
      self.truncated |= truncated;
    }
  }
}

fn completed(value: &Value) -> bool {
  value.get("status").is_none_or(|status| status == "completed") && value["error"].is_null()
}

fn input_text(part: &Value) -> Option<&str> {
  if part["type"] != "input_text" {
    return None;
  }
  part["text"].as_str().map(str::trim)
}

fn planned_action(input: &Value) -> Option<Value> {
  let user = input.as_array()?.iter().rfind(|item| item["role"] == "user")?;
  let parts = user["content"].as_array()?;
  // Codex writes each delimiter as its own part. Never search inside quoted
  // tool results or fall back to an older block if the latest is incomplete.
  let start = parts.iter().rposition(|part| input_text(part) == Some(START))?;
  let parts = &parts[start + 1..];
  let end = parts.iter().position(|part| input_text(part) == Some(END))?;
  let block = &parts[..end];
  let label = block.iter().position(|part| input_text(part) == Some(ACTION))?;
  serde_json::from_str(input_text(block.get(label + 1)?)?).ok()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::requests::llm_summary::{collect_response, CollectedContent};
  use serde_json::json;

  fn review_stream(events: &[Value]) -> Option<ApprovalReview> {
    let stream: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
    let mut content = CollectedContent {
      approval_review: Some(ApprovalReview::default()),
      ..CollectedContent::default()
    };
    collect_response(stream.as_bytes(), &mut content);
    content.into_summary().approval_review
  }

  fn message(decision: Value) -> Value {
    json!({
      "type": "message", "role": "assistant", "status": "completed",
      "content": [{"type": "output_text", "text": decision.to_string()}]
    })
  }

  #[test]
  fn approval_stream_prefers_final_response_and_skips_partial_or_failed_output() {
    let item = message(json!({"outcome":"allow"}));
    let done = json!({"type":"response.output_item.done","item":item});
    assert_eq!(
      review_stream(std::slice::from_ref(&done)).unwrap().outcome.as_deref(),
      Some("allow")
    );
    for kind in ["response.incomplete", "response.failed", "error"] {
      assert!(review_stream(&[done.clone(), json!({"type":kind})]).is_none());
    }
    let delta = json!({"type":"response.output_text.delta","delta":"{\"outcome\":\"allow\"}"});
    assert!(review_stream(&[delta]).is_none());
    let final_item = message(json!({"outcome":"deny","risk_level":"unrecognized","user_authorization":"unknown"}));
    let completed = json!({"type":"response.completed","response":{"output":[final_item]}});
    let review = review_stream(&[done, completed]).unwrap();
    assert_eq!(review.outcome.as_deref(), Some("deny"));
    assert_eq!(review.user_authorization.as_deref(), Some("unknown"));
    assert!(review.risk_level.is_none());
  }

  #[test]
  fn approval_requires_a_final_structured_assistant_reply() {
    let mut item = message(json!({"outcome":"allow"}));
    let invalid = message(json!({"outcome":"pending","rationale":"no decision"}));
    let mut commentary = item.clone();
    commentary["phase"] = json!("commentary");
    let mut review = ApprovalReview::default();
    review.collect_response(&json!({"output":[item,invalid]}));
    review.collect_response(&json!({"output":[commentary]}));
    review.collect_response(&json!({"status":"incomplete","output":[item]}));
    item["role"] = json!("user");
    review.collect_response(&json!({"output":[item]}));
    assert_eq!(review, ApprovalReview::default());
  }

  fn prompt(command: Value) -> Value {
    json!({"role":"user","content":[
      {"type":"input_text","text":START},
      {"type":"input_text","text":ACTION},
      {"type":"input_text","text":json!({"command":command}).to_string()},
      {"type":"input_text","text":END}
    ]})
  }

  #[test]
  fn approval_skips_old_or_unbounded_actions_and_limits_unicode_previews() {
    let old = prompt(json!("old"));
    let mut current = prompt(json!(["echo", "one argument"]));
    let mut review = ApprovalReview::default();
    review.collect_request(&json!({"input":[old,current]}));
    assert_eq!(review.action.as_deref(), Some(r#"["echo","one argument"]"#));
    current["content"].as_array_mut().unwrap().pop();
    assert!(planned_action(&json!([old, current])).is_none());
    let mut incomplete = old;
    incomplete["content"]
      .as_array_mut()
      .unwrap()
      .push(json!({"type":"input_text","text":START}));
    assert!(planned_action(&json!([incomplete])).is_none());
    let long = "子".repeat(MAX_REVIEW_CHARS + 1);
    review.collect_request(&json!({"input":[prompt(json!(long))]}));
    review.collect_decision(&message(json!({"outcome":"allow","rationale":long})));
    assert!(review.truncated);
    assert_eq!(review.action, review.rationale);
    assert_eq!(review.action.unwrap(), format!("{}…", "子".repeat(MAX_REVIEW_CHARS)));
  }
}
