//! Request purposes for inspection and provider request policies.
//! Unrecognized requests have no assigned purpose.

use crate::endpoint::{Endpoint, RequestEndpoint};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestPurpose {
  Compaction,
  ImageUnderstanding,
}

impl RequestPurpose {
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Compaction => "compaction",
      Self::ImageUnderstanding => "image_understanding",
    }
  }
}

/// The concrete signal that identified a request's purpose. Prompt sources
/// name a recognized template, independently of the configured wire identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestClassificationSource {
  Endpoint,
  RequestField,
  CodexPrompt,
  ClaudeCodePrompt,
  OpencodePrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestClassification {
  pub purpose: RequestPurpose,
  pub source: RequestClassificationSource,
}

const CODEX_COMPACTION_PREFIX: &str = "You are performing a CONTEXT CHECKPOINT COMPACTION.";
const CODEX_HANDOFF_INSTRUCTION: &str = "Create a handoff summary for another LLM that will resume the task.";
const OPENCODE_LEGACY_SYSTEM: &str = "You are a helpful AI assistant tasked with summarizing conversations.";
const OPENCODE_LEGACY_PROMPT: &str = "Provide a detailed prompt for continuing our conversation above.";

/// Compaction takes precedence over any images carried in the history.
pub fn classify_request(endpoint: &RequestEndpoint, body: &Value) -> Option<RequestClassification> {
  let path = endpoint.as_str().split(['?', '#']).next()?.trim_end_matches('/');
  let compaction = |source| RequestClassification {
    purpose: RequestPurpose::Compaction,
    source,
  };
  if path.ends_with("/responses/compact") {
    return Some(compaction(RequestClassificationSource::Endpoint));
  }
  let operation = endpoint.resolved().or_else(|| Endpoint::infer_from(path))?;
  if let Some(source) = compaction_source(operation, body) {
    return Some(compaction(source));
  }
  has_active_image_input(operation, body).then_some(RequestClassification {
    purpose: RequestPurpose::ImageUnderstanding,
    source: RequestClassificationSource::RequestField,
  })
}

/// Fallback for older recordings without an active input flag. Direct image
/// operations can also report image tokens, so only apply this to conversations.
pub fn has_image_input_usage(operation: Option<&str>, input_image_tokens: Option<u64>) -> bool {
  matches!(operation, Some("responses" | "chat_completions" | "messages"))
    && input_image_tokens.is_some_and(|count| count > 0)
}

fn present(field: &Value) -> bool {
  field.as_str().is_some_and(|value| !value.trim().is_empty())
}

fn has_image_reference(part: &Value) -> bool {
  present(&part["image_url"]) || present(&part["file_id"])
}

fn is_image_part(operation: Endpoint, part: &Value) -> bool {
  match (operation, part["type"].as_str()) {
    (Endpoint::Responses, Some("input_image")) => has_image_reference(part),
    (Endpoint::ChatCompletions, Some("image_url")) => present(&part["image_url"]["url"]) || present(&part["image_url"]),
    (Endpoint::Messages, Some("image")) => {
      let source = &part["source"];
      present(&source["data"]) || present(&source["url"]) || present(&source["file_id"])
    }
    _ => false,
  }
}

fn has_image_parts(operation: Endpoint, content: &Value) -> bool {
  content
    .as_array()
    .is_some_and(|parts| parts.iter().any(|part| is_image_part(operation, part)))
}

/// None ends the result batch. A text-only tool can run alongside an image tool.
fn tool_result_has_image(operation: Endpoint, item: &Value) -> Option<bool> {
  match operation {
    Endpoint::ChatCompletions if item["role"] == "tool" => Some(has_image_parts(operation, &item["content"])),
    Endpoint::Responses if item.get("role").is_none() || item["role"] == "tool" => {
      let output = &item["output"];
      match item["type"].as_str()? {
        "function_call_output" | "custom_tool_call_output" => Some(has_image_parts(operation, output)),
        "computer_call_output" => Some(output["type"] == "computer_screenshot" && has_image_reference(output)),
        "shell_call_output" | "local_shell_call_output" | "apply_patch_call_output" | "tool_search_output" => {
          Some(false)
        }
        _ => None,
      }
    }
    _ => None,
  }
}

fn is_text_developer_note(item: &Value) -> bool {
  if item["role"] != "developer" || item.get("type").is_some_and(|kind| kind != "message") {
    return false;
  }
  match &item["content"] {
    Value::String(text) => !text.trim().is_empty(),
    Value::Array(parts) => {
      !parts.is_empty()
        && parts
          .iter()
          .all(|part| matches!(part["type"].as_str(), Some("input_text" | "text")) && present(&part["text"]))
    }
    _ => false,
  }
}

/// Image tokens can include conversation history. Determine purpose from
/// the final message or the group of tool results being returned together.
fn has_active_image_input(operation: Endpoint, body: &Value) -> bool {
  let items = match operation {
    Endpoint::Responses => &body["input"],
    Endpoint::ChatCompletions | Endpoint::Messages => &body["messages"],
  };
  let items = match items {
    Value::Array(items) => items.as_slice(),
    Value::Object(_) => core::slice::from_ref(items),
    _ => return false,
  };
  let Some(last) = items.last() else { return false };
  if last["role"] == "user" && matches!(last["type"].as_str(), Some("message") | None) {
    return last["content"].as_array().is_some_and(|parts| {
      parts.iter().any(|part| {
        is_image_part(operation, part)
          || (operation == Endpoint::Messages
            && part["type"] == "tool_result"
            && has_image_parts(operation, &part["content"]))
      })
    });
  }
  // Some Responses clients send the content blocks directly in input.
  let direct_part = |item: &Value| {
    item.get("role").is_none() && matches!(item["type"].as_str(), Some("input_image" | "input_text" | "input_file"))
  };
  if operation == Endpoint::Responses && direct_part(last) {
    return items
      .iter()
      .rev()
      .take_while(|item| direct_part(item))
      .any(|item| is_image_part(operation, item));
  }
  // Codex can append developer notes after returning tool results. Skip only
  // that suffix so a later turn or tool call still ends the current batch.
  items
    .iter()
    .rev()
    .skip_while(|item| operation == Endpoint::Responses && is_text_developer_note(item))
    .map_while(|item| tool_result_has_image(operation, item))
    .any(|has_image| has_image)
}

/// Only the active input item or user block can signal prompt-based compaction.
fn compaction_source(operation: Endpoint, body: &Value) -> Option<RequestClassificationSource> {
  let explicit_field = match operation {
    // Codex remote compaction appends this request control after the history.
    // https://github.com/openai/codex/blob/main/codex-rs/core/src/compact_remote_v2_attempt.rs
    Endpoint::Responses => {
      body
        .get("input")
        .and_then(Value::as_array)
        .and_then(|items| items.last())
        .and_then(|item| item.get("type"))
        .and_then(Value::as_str)
        == Some("compaction_trigger")
    }
    // https://platform.claude.com/docs/en/build-with-claude/compaction-on-demand
    // The beta header also accompanies normal requests carrying an old summary.
    Endpoint::Messages => {
      body
        .get("compaction")
        .and_then(|value| value.get("type"))
        .and_then(Value::as_str)
        == Some("summarize")
    }
    Endpoint::ChatCompletions => false,
  };
  if explicit_field {
    return Some(RequestClassificationSource::RequestField);
  }
  let text = active_user_text(body)?.trim();
  if is_codex_compaction(text) {
    Some(RequestClassificationSource::CodexPrompt)
  } else if is_opencode_compaction(body, text) {
    Some(RequestClassificationSource::OpencodePrompt)
  } else if is_claude_code_compaction(text) {
    Some(RequestClassificationSource::ClaudeCodePrompt)
  } else {
    None
  }
}

fn active_user_text(body: &Value) -> Option<&str> {
  let item = if let Some(input) = body.get("input") {
    if let Some(text) = input.as_str() {
      return Some(text);
    }
    match input.as_array() {
      Some(items) => items.last()?,
      None => input,
    }
  } else {
    body.get("messages")?.as_array()?.last()?
  };
  if item.get("role")?.as_str()? != "user" {
    return None;
  }
  if item
    .get("type")
    .and_then(Value::as_str)
    .is_some_and(|kind| kind != "message")
  {
    return None;
  }
  content_text(item.get("content")?)
}

fn content_text(content: &Value) -> Option<&str> {
  if let Some(text) = content.as_str() {
    return Some(text);
  }
  let block = content.as_array()?.last()?;
  match block.get("type")?.as_str()? {
    "text" | "input_text" => block.get("text")?.as_str(),
    _ => None,
  }
}

fn system_starts_with(body: &Value, prefix: &str) -> bool {
  [body.get("instructions"), body.get("system")]
    .into_iter()
    .flatten()
    .any(|content| content_starts_with(content, prefix))
    || body.get("messages").and_then(Value::as_array).is_some_and(|messages| {
      messages.iter().any(|message| {
        matches!(
          message.get("role").and_then(Value::as_str),
          Some("system" | "developer")
        ) && message
          .get("content")
          .is_some_and(|content| content_starts_with(content, prefix))
      })
    })
}

fn content_starts_with(content: &Value, prefix: &str) -> bool {
  content
    .as_str()
    .is_some_and(|text| text.trim_start().starts_with(prefix))
    || content.as_array().is_some_and(|blocks| {
      blocks.iter().any(|block| {
        matches!(block.get("type").and_then(Value::as_str), Some("text" | "input_text"))
          && block
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| text.trim_start().starts_with(prefix))
      })
    })
}

fn is_codex_compaction(text: &str) -> bool {
  // https://github.com/openai/codex/blob/main/codex-rs/prompts/templates/compact/prompt.md
  text
    .strip_prefix(CODEX_COMPACTION_PREFIX)
    .is_some_and(|tail| tail.trim_start().starts_with(CODEX_HANDOFF_INSTRUCTION))
}

fn is_claude_code_compaction(text: &str) -> bool {
  // Anthropic's published @anthropic-ai/claude-code 2.1.0 uses the summary-first
  // template. Newer observed requests prepend the tool prohibition:
  // https://github.com/anthropics/claude-code/issues/70459
  let summary_instruction = "Your task is to create a detailed summary of the conversation so far";
  let recognized_start = (text.starts_with("CRITICAL: Respond with TEXT ONLY.") && text.contains(summary_instruction))
    || (text
      .strip_prefix(summary_instruction)
      .is_some_and(|tail| tail.starts_with(','))
      && text.contains("code patterns, and architectural decisions"));
  recognized_start && text.contains("<analysis>") && text.contains("<summary>")
}

fn is_opencode_compaction(body: &Value, text: &str) -> bool {
  if system_starts_with(body, OPENCODE_LEGACY_SYSTEM) && text.starts_with(OPENCODE_LEGACY_PROMPT) {
    return true;
  }
  // https://github.com/anomalyco/opencode/blob/dev/packages/core/src/session/compaction.ts
  let Some(conversation) = text.strip_prefix("Here is the conversation so far:") else {
    return false;
  };
  if !conversation.trim_start().starts_with("<conversation>") {
    return false;
  }
  // Ignore the transcript itself, which may contain earlier compaction prompts.
  let Some((_, instructions)) = text.rsplit_once("</conversation>") else {
    return false;
  };
  let instructions = instructions.trim_start();
  instructions.starts_with("Create a new anchored summary")
    || (instructions.starts_with("Here is the summary of the conversation before")
      && instructions.contains("<prior-summary>")
      && instructions.rsplit_once("</prior-summary>").is_some_and(|(_, tail)| {
        tail
          .trim_start()
          .starts_with("The <prior-summary> summarizes everything")
      }))
}

#[cfg(test)]
mod tests {
  use super::*;
  use alloc::string::String;
  use serde_json::json;

  fn compaction(source: RequestClassificationSource) -> Option<RequestClassification> {
    Some(RequestClassification {
      purpose: RequestPurpose::Compaction,
      source,
    })
  }

  fn codex_prompt() -> String {
    format!("{CODEX_COMPACTION_PREFIX}\n\n{CODEX_HANDOFF_INSTRUCTION}\nInclude progress and next steps.")
  }

  #[test]
  fn image_inputs_are_scoped_to_the_current_message_or_tool_results() {
    let input = json!({"type": "input_image", "image_url": "data:image/png;base64,aW1n"});
    let image = json!({"type": "image", "source": {"type":"base64", "data":"aW1n"}});
    for (endpoint, body) in [
      (Endpoint::Responses.into(), json!({"input": [input]})),
      (
        Endpoint::Responses.into(),
        json!({"input": [input, {"type":"input_text","text":"describe"}]}),
      ),
      (
        Endpoint::Responses.into(),
        json!({"input":{"role":"user","content":[input]}}),
      ),
      (
        RequestEndpoint::custom("/backend-api/codex/responses?client_version=test"),
        json!({"input": [
          {"role": "assistant", "content": "send it"},
          {"type": "message", "role": "user", "content": [input, {"type":"input_text","text":"describe"}]}
        ]}),
      ),
      (
        Endpoint::Responses.into(),
        json!({"input": [{"type": "custom_tool_call_output", "output": [input]}]}),
      ),
      (
        Endpoint::Responses.into(),
        json!({"input": [{"type": "function_call_output", "output": [{"type":"input_image","file_id":"file"}]}]}),
      ),
      (
        Endpoint::Responses.into(),
        json!({"input": [
          {"type":"function_call_output","output":[input]},
          {"type":"custom_tool_call_output","output":"parallel result"},
          {"type":"shell_call_output","output":[]}
        ]}),
      ),
      (
        Endpoint::ChatCompletions.into(),
        json!({"messages": [{"role":"user","content":[{"type":"image_url","image_url":{"url":"https://example.test/image"}}]}]}),
      ),
      (
        Endpoint::ChatCompletions.into(),
        json!({"messages":[
          {"role":"tool","content":[{"type":"image_url","image_url":"image"}]},
          {"role":"tool","content":"parallel result"}
        ]}),
      ),
      (
        Endpoint::Messages.into(),
        json!({"messages": [{"role":"user","content":[image]}]}),
      ),
      (
        Endpoint::Messages.into(),
        json!({"messages": [{"role":"user","content":[{"type":"tool_result","content":[image]}]}]}),
      ),
    ] {
      let classification = classify_request(&endpoint, &body).unwrap();
      assert_eq!(classification.purpose.as_str(), "image_understanding");
      assert_eq!(
        serde_json::to_value(classification).unwrap(),
        json!({"purpose":"image_understanding","source":"request_field"})
      );
    }
  }

  #[test]
  fn only_current_computer_screenshots_count_as_image_input() {
    let endpoint = Endpoint::Responses.into();
    for output in [
      json!({"type":"computer_screenshot","file_id":"file"}),
      json!({"type":"computer_screenshot","image_url":"data:image/png;base64,aW1n"}),
    ] {
      let screenshot = json!({"type":"computer_call_output","output":output});
      let current = json!({"input":[screenshot, {"type":"function_call_output","output":"text"}]});
      assert_eq!(
        classify_request(&endpoint, &current).unwrap().purpose,
        RequestPurpose::ImageUnderstanding
      );
      let replay = json!({"input":[screenshot, {"role":"user","content":"continue"}]});
      assert_eq!(classify_request(&endpoint, &replay), None);
    }
    for output in [
      json!({"type":"computer_screenshot","file_id":" "}),
      json!({"type":"other","image_url":"image"}),
    ] {
      let body = json!({"input":[{"type":"computer_call_output","output":output}]});
      assert_eq!(classify_request(&endpoint, &body), None);
    }
  }

  #[test]
  fn responses_tool_images_survive_trailing_developer_notes() {
    let endpoint = RequestEndpoint::custom("/backend-api/codex/responses");
    let tool = json!({"type":"custom_tool_call_output","output":[{"type":"input_image","file_id":"file"}]});
    let note = json!({"type":"message","role":"developer","content":[{"type":"input_text","text":"note"}]});
    let screenshot = json!({"type":"computer_call_output","output":{"type":"computer_screenshot","file_id":"file"}});
    for input in [
      json!([tool, note]),
      json!([tool, {"type":"function_call_output","output":"done"}, note, note]),
      json!([screenshot, {"role":"developer","content":"note"}]),
      json!([tool, {"role":"developer","content":[{"type":"text","text":"note"}]}]),
    ] {
      let body = json!({"input":input});
      assert_eq!(
        classify_request(&endpoint, &body).map(|c| c.purpose),
        Some(RequestPurpose::ImageUnderstanding),
        "{input}"
      );
    }
  }

  #[test]
  fn developer_notes_only_expose_the_immediately_preceding_responses_tool_batch() {
    let endpoint = Endpoint::Responses.into();
    let image = json!({"type":"input_image","file_id":"file"});
    let tool = json!({"type":"custom_tool_call_output","output":[image]});
    let note = json!({"role":"developer","content":"note"});
    for boundary in [
      json!({"role":"assistant","content":"done"}),
      json!({"role":"user","content":"continue"}),
      json!({"role":"system","content":"note"}),
      json!({"type":"reasoning"}),
      json!({"type":"function_call"}),
      json!({"type":"unknown","role":"developer","content":"note"}),
      json!({"role":"developer","content":[]}),
      json!({"role":"developer","content":[{"type":"input_text","text":42}]}),
      json!({"role":"developer","content":[image,{"type":"input_text","text":"note"}]}),
    ] {
      let body = json!({"input":[tool, boundary, note]});
      assert_eq!(classify_request(&endpoint, &body), None, "{boundary}");
    }
    let user = json!({"input":[{"role":"user","content":[image]},note]});
    assert_eq!(classify_request(&endpoint, &user), None);
    let chat = json!({"messages":[{"role":"tool","content":[{"type":"image_url","image_url":"image"}]},note]});
    assert_eq!(classify_request(&Endpoint::ChatCompletions.into(), &chat), None);
  }

  #[test]
  fn replayed_images_do_not_classify_follow_up_requests() {
    let image = json!({"type":"input_image","file_id":"f"});
    let user = json!({"role":"user","content":[image]});
    let tool = json!({"type":"function_call_output","output":[image]});
    for last in [
      json!({"role":"user","content":"continue"}),
      json!({"type":"message","role":"user","content":[{"type":"input_text","text":"continue"}]}),
      json!({"type":"message","role":"developer","content":[image]}),
      json!({"role":"assistant","content":"answer"}),
      json!({"type":"reasoning","summary":[]}),
      json!({"type":"function_call_output","output":"text"}),
    ] {
      let body = json!({"input":[user, tool, {"type":"function_call","name":"read"}, last]});
      assert_eq!(classify_request(&Endpoint::Responses.into(), &body), None);
    }
    let follow_up = json!({"role":"user","content":"continue"});
    let chat_image = json!({"role":"user","content":[{"type":"image_url","image_url":{"url":"image"}}]});
    let messages_image = json!({"type":"image","source":{"type":"base64","data":"aW1n"}});
    for (endpoint, body) in [
      (Endpoint::Responses, json!({"input":[user, follow_up]})),
      (Endpoint::Responses, json!({"input":[tool, follow_up]})),
      (Endpoint::ChatCompletions, json!({"messages":[chat_image, follow_up]})),
      (
        Endpoint::ChatCompletions,
        json!({"messages":[chat_image, {"role":"tool","content":"text"}]}),
      ),
      (
        Endpoint::Messages,
        json!({"messages":[
          {"role":"user","content":[{"type":"tool_result","content":[messages_image]}]},
          {"role":"assistant","content":"answer"}, follow_up
        ]}),
      ),
    ] {
      assert_eq!(classify_request(&endpoint.into(), &body), None);
    }
  }

  #[test]
  fn output_declarations_text_and_empty_references_are_not_image_inputs() {
    let input = json!({"type": "input_image", "file_id": "f"});
    for body in [
      json!({"tools":[{"type":"image_generation"}], "input":"draw a tree"}),
      json!({"input":[{"type":"image_generation_call","result":"aW1n"}]}),
      json!({"input":[{"role":"assistant","content":[input]}]}),
      json!({"input":[{"role":"assistant","type":"function_call_output","output":[input]}]}),
      json!({"input":[{"type":"function_call_output","output":serde_json::to_string(&input).unwrap()}]}),
      json!({"input":[{"type":"input_image","image_url":" "}]}),
      json!({"input":[{"type":"input_file","file_id":"f"}]}),
      json!({"input":[{"type":"output_image","image_url":"image"}]}),
      json!({"messages":[{"role":"user","content":[input]}]}),
    ] {
      assert_eq!(classify_request(&Endpoint::Responses.into(), &body), None);
    }
    let body = json!({"input":[input]});
    assert_eq!(classify_request(&RequestEndpoint::custom("/images/edits"), &body), None);
  }

  #[test]
  fn input_images_do_not_override_compaction() {
    let input = json!({"type":"input_image","file_id":"f"});
    for (last, source) in [
      (
        json!({"type":"compaction_trigger"}),
        RequestClassificationSource::RequestField,
      ),
      (
        json!({"role":"user","content":codex_prompt()}),
        RequestClassificationSource::CodexPrompt,
      ),
    ] {
      let body = json!({"input":[input,last]});
      assert_eq!(classify_request(&Endpoint::Responses.into(), &body), compaction(source));
    }
  }

  #[test]
  fn dedicated_endpoint_does_not_depend_on_body() {
    for path in [
      "/responses/compact",
      "/v1/responses/compact",
      "/backend-api/codex/responses/compact",
      "/v1/responses/compact/?client_version=test",
    ] {
      assert_eq!(
        classify_request(&RequestEndpoint::custom(path), &Value::Null),
        compaction(RequestClassificationSource::Endpoint),
        "{path}"
      );
    }
    for path in [
      "/responses",
      "/responses/compact-extra",
      "/responses/compact/history",
      "/compact",
    ] {
      assert_eq!(
        classify_request(&RequestEndpoint::custom(path), &Value::Null),
        None,
        "{path}"
      );
    }
  }

  #[test]
  fn codex_prompt_supports_endpoint_message_shapes() {
    let prompt = codex_prompt();
    for (endpoint, body) in [
      (Endpoint::Responses.into(), json!({"input": prompt})),
      (
        Endpoint::Responses.into(),
        json!({"input": {"role": "user", "content": prompt}}),
      ),
      (
        Endpoint::Responses.into(),
        json!({"input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": prompt}]}]}),
      ),
      (
        Endpoint::ChatCompletions.into(),
        json!({"messages": [{"role": "user", "content": prompt}]}),
      ),
      (
        Endpoint::Messages.into(),
        json!({"messages": [{"role": "user", "content": [{"type": "text", "text": prompt}]}]}),
      ),
      (
        RequestEndpoint::custom("/v1/responses?client_version=test"),
        json!({"input": prompt}),
      ),
    ] {
      assert_eq!(
        classify_request(&endpoint, &body),
        compaction(RequestClassificationSource::CodexPrompt)
      );
    }
  }

  #[test]
  fn responses_compaction_trigger_is_an_explicit_request_field() {
    let body = json!({"input": [
      {"role": "user", "content": "work on the task"},
      {"type": "compaction", "encrypted_content": "previous summary"},
      {"type": "compaction_trigger"}
    ]});
    for endpoint in [
      Endpoint::Responses.into(),
      RequestEndpoint::custom("/backend-api/codex/responses"),
      RequestEndpoint::custom("/v1/responses?client_version=test"),
    ] {
      assert_eq!(
        classify_request(&endpoint, &body),
        compaction(RequestClassificationSource::RequestField)
      );
    }
    for endpoint in [
      Endpoint::Messages.into(),
      Endpoint::ChatCompletions.into(),
      RequestEndpoint::custom("/search"),
    ] {
      assert_eq!(classify_request(&endpoint, &body), None);
    }
  }

  #[test]
  fn historical_or_nested_triggers_are_not_active_compaction() {
    for body in [
      json!({"input": [{"type": "compaction_trigger"}, {"role": "user", "content": "continue"}]}),
      json!({"input": [{"type": "compaction_trigger"}, {"type": "function_call_output", "output": "done"}]}),
      json!({"input": [{"type": "compaction", "encrypted_content": "previous summary"}]}),
      json!({"input": [{"role": "user", "content": [{"type": "compaction_trigger"}]}]}),
      json!({"input": [{"type": "compaction_trigger_extra"}]}),
      json!({"input": "Explain compaction_trigger"}),
      json!({"input": []}),
    ] {
      assert_eq!(classify_request(&Endpoint::Responses.into(), &body), None, "{body}");
    }
  }

  #[test]
  fn history_and_tool_results_do_not_classify_active_request() {
    let prompt = codex_prompt();
    for body in [
      json!({"input": [{"role": "user", "content": prompt}, {"role": "assistant", "content": "summary"}]}),
      json!({"input": [{"role": "user", "content": prompt}, {"role": "user", "content": "continue"}]}),
      json!({"input": [{"role": "user", "content": prompt}, {"type": "function_call_output", "output": "done"}]}),
      json!({"messages": [{"role": "tool", "content": prompt}]}),
      json!({"messages": [{"role": "user", "content": [{"type": "tool_result", "content": prompt}]}]}),
      json!({"messages": [{"role": "user", "content": [{"type": "text", "text": prompt}, {"type": "text", "text": "explain this template"}]}]}),
    ] {
      assert_eq!(classify_request(&Endpoint::Responses.into(), &body), None, "{body}");
    }
  }

  #[test]
  fn mentions_and_replayed_state_are_not_new_compaction() {
    for body in [
      json!({"input": "Please summarize the conversation so far."}),
      json!({"input": format!("Explain this prompt:\n{}", codex_prompt())}),
      json!({"input": CODEX_COMPACTION_PREFIX}),
      json!({"input": [{"type": "compaction", "encrypted_content": "previous summary"}, {"role": "user", "content": "continue"}]}),
      json!({"context_management": [{"type": "compaction", "compact_threshold": 10000}], "input": "continue"}),
      json!({"messages": [{"role": "assistant", "content": [{"type": "compaction", "content": "previous summary"}]}, {"role": "user", "content": "continue"}]}),
    ] {
      assert_eq!(classify_request(&Endpoint::Responses.into(), &body), None, "{body}");
    }
    assert_eq!(
      classify_request(&RequestEndpoint::custom("/search"), &json!({"input": codex_prompt()})),
      None
    );
  }

  #[test]
  fn anthropic_on_demand_field_is_endpoint_specific() {
    let body =
      json!({"compaction": {"type": "summarize"}, "messages": [{"role": "assistant", "content": "last turn"}]});
    assert_eq!(
      classify_request(&Endpoint::Messages.into(), &body),
      compaction(RequestClassificationSource::RequestField)
    );
    assert_eq!(classify_request(&Endpoint::Responses.into(), &body), None);
    for compaction_field in [
      Value::Null,
      json!(true),
      json!({"type": "other"}),
      json!({"instructions": "summarize"}),
    ] {
      assert_eq!(
        classify_request(&Endpoint::Messages.into(), &json!({"compaction": compaction_field})),
        None
      );
    }
  }

  #[test]
  fn claude_code_prompt_requires_distinctive_instructions() {
    let prompt = "CRITICAL: Respond with TEXT ONLY. Do not use tools.\nYour task is to create a detailed summary of the conversation so far.\nUse <analysis> and <summary>.";
    let body = json!({"messages": [{"role": "user", "content": [{"type": "text", "text": "earlier content"}, {"type": "text", "text": prompt}]}]});
    assert_eq!(
      classify_request(&Endpoint::Messages.into(), &body),
      compaction(RequestClassificationSource::ClaudeCodePrompt)
    );
    let legacy = "Your task is to create a detailed summary of the conversation so far, paying close attention to the user's explicit requests and your previous actions.\nCapture technical details, code patterns, and architectural decisions.\n<analysis>\n<summary>";
    assert_eq!(
      classify_request(
        &Endpoint::Messages.into(),
        &json!({"messages": [{"role": "user", "content": legacy}]})
      ),
      compaction(RequestClassificationSource::ClaudeCodePrompt)
    );
    for text in [
      "CRITICAL: Respond with TEXT ONLY. Explain this code.",
      "Your task is to create a detailed summary of the conversation so far.",
      "Explain the phrase CRITICAL: Respond with TEXT ONLY.",
    ] {
      assert_eq!(
        classify_request(
          &Endpoint::Messages.into(),
          &json!({"messages": [{"role": "user", "content": text}]})
        ),
        None
      );
    }
  }

  #[test]
  fn opencode_legacy_requires_system_and_user_template() {
    for body in [
      json!({"system": OPENCODE_LEGACY_SYSTEM, "messages": [{"role": "user", "content": OPENCODE_LEGACY_PROMPT}]}),
      json!({"system": [{"type": "text", "text": OPENCODE_LEGACY_SYSTEM}], "messages": [{"role": "user", "content": OPENCODE_LEGACY_PROMPT}]}),
      json!({"messages": [{"role": "system", "content": OPENCODE_LEGACY_SYSTEM}, {"role": "user", "content": OPENCODE_LEGACY_PROMPT}]}),
      json!({"instructions": OPENCODE_LEGACY_SYSTEM, "input": OPENCODE_LEGACY_PROMPT}),
    ] {
      assert_eq!(
        classify_request(&Endpoint::ChatCompletions.into(), &body),
        compaction(RequestClassificationSource::OpencodePrompt)
      );
    }
    assert_eq!(
      classify_request(
        &Endpoint::ChatCompletions.into(),
        &json!({"messages": [{"role": "user", "content": OPENCODE_LEGACY_PROMPT}]})
      ),
      None
    );
    assert_eq!(
      classify_request(
        &Endpoint::ChatCompletions.into(),
        &json!({"system": OPENCODE_LEGACY_SYSTEM, "messages": [{"role": "user", "content": "continue the task"}]})
      ),
      None
    );
  }

  #[test]
  fn opencode_anchored_templates_ignore_transcript_contents() {
    let conversation = format!(
      "Here is the conversation so far:\n\n<conversation>\n{}\n</conversation>\n\n",
      codex_prompt()
    );
    for instruction in [
      "Create a new anchored summary from the conversation history.",
      "Here is the summary of the conversation before the <conversation> above:\n\n<prior-summary>\nearlier summary\n</prior-summary>\n\nThe <prior-summary> summarizes everything that happened before the <conversation>. Construct a new summary that combines both.",
    ] {
      assert_eq!(
        classify_request(&Endpoint::Responses.into(), &json!({"input": format!("{conversation}{instruction}")})),
        compaction(RequestClassificationSource::OpencodePrompt)
      );
    }
    assert_eq!(
      classify_request(
        &Endpoint::Responses.into(),
        &json!({"input": format!("{conversation}Continue working.")})
      ),
      None
    );
  }

  #[test]
  fn classification_round_trips_with_snake_case_fields() {
    let classification = compaction(RequestClassificationSource::ClaudeCodePrompt).unwrap();
    let serialized = json!({"purpose": "compaction", "source": "claude_code_prompt"});
    assert_eq!(serde_json::to_value(classification).unwrap(), serialized);
    assert_eq!(
      serde_json::from_value::<RequestClassification>(serialized).unwrap(),
      classification
    );
  }
}
