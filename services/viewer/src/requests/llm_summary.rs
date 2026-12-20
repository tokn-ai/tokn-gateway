mod approval;
mod capture;
mod images;
mod multipart;
mod transcription;

pub use approval::ApprovalReview;
pub use images::{ImageRequestSummary, ImageSettings, ImageUsage};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::Path;
pub(crate) use transcription::transcription_text;
pub use transcription::{
  get_request_transcription, get_request_transcription_audio, RequestTranscription, RequestTranscriptionAudio,
};

use crate::Result;

const MAX_PREVIEW_CHARS: usize = 280;
const MAX_DESCRIPTION_CHARS: usize = 240;
const MAX_LABEL_CHARS: usize = 120;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LlmMessageSummary {
  pub index: usize,
  pub role: String,
  pub phase: String,
  pub kind: String,
  pub name: Option<String>,
  pub call_id: Option<String>,
  pub preview: Option<String>,
  pub truncated: bool,
  pub content_bytes: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub image_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LlmToolDefinitionSummary {
  pub index: usize,
  pub name: String,
  pub kind: String,
  pub description: Option<String>,
  pub truncated: bool,
  pub schema_bytes: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LlmRequestContentSummary {
  pub messages: Vec<LlmMessageSummary>,
  pub tool_definitions: Vec<LlmToolDefinitionSummary>,
  pub warning: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub image_request: Option<ImageRequestSummary>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub approval_review: Option<ApprovalReview>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LlmItemDetail {
  pub index: usize,
  pub value: Value,
}

struct CollectedMessage {
  summary: LlmMessageSummary,
  value: Value,
}

struct MessageMetadata<'a> {
  role: &'a str,
  phase: &'a str,
  kind: &'a str,
  name: Option<&'a str>,
  call_id: Option<&'a str>,
}

struct CollectedToolDefinition {
  summary: LlmToolDefinitionSummary,
  value: Value,
}

#[derive(Default)]
struct CollectedContent {
  messages: Vec<CollectedMessage>,
  tool_definitions: Vec<CollectedToolDefinition>,
  image_request: Option<ImageRequestSummary>,
  approval_review: Option<ApprovalReview>,
  tool_names_by_call_id: HashMap<String, String>,
  warnings: Vec<String>,
}

impl CollectedContent {
  fn warning(&mut self, context: &str, error: impl std::fmt::Display) {
    self.warnings.push(format!("{context}: {error}"));
  }

  fn into_summary(self) -> LlmRequestContentSummary {
    LlmRequestContentSummary {
      messages: self.messages.into_iter().map(|message| message.summary).collect(),
      tool_definitions: self
        .tool_definitions
        .into_iter()
        .map(|definition| definition.summary)
        .collect(),
      warning: (!self.warnings.is_empty()).then(|| self.warnings.join("; ")),
      image_request: self.image_request,
      approval_review: self
        .approval_review
        .filter(|review| review.action.is_some() || review.outcome.is_some()),
    }
  }
}

/// Return the complete semantic index for an LLM request. The response is
/// limited to short previews and metadata; complete message and definition
/// values are available through the item detail queries.
pub fn get_request_llm_summary(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
) -> Result<Option<LlmRequestContentSummary>> {
  Ok(load_request_content(requests_dir, day, request_id, row_id)?.map(CollectedContent::into_summary))
}

pub fn get_request_llm_message(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
  message_index: usize,
) -> Result<Option<LlmItemDetail>> {
  let Some(content) = load_request_content(requests_dir, day, request_id, row_id)? else {
    return Ok(None);
  };
  Ok(
    content
      .messages
      .into_iter()
      .nth(message_index)
      .map(|message| LlmItemDetail {
        index: message_index,
        value: message.value,
      }),
  )
}

pub fn get_request_llm_tool_definition(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
  tool_index: usize,
) -> Result<Option<LlmItemDetail>> {
  let Some(content) = load_request_content(requests_dir, day, request_id, row_id)? else {
    return Ok(None);
  };
  Ok(
    content
      .tool_definitions
      .into_iter()
      .nth(tool_index)
      .map(|definition| LlmItemDetail {
        index: tool_index,
        value: definition.value,
      }),
  )
}

fn load_request_content(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
) -> Result<Option<CollectedContent>> {
  let Some(capture) = capture::load(requests_dir, day, request_id, row_id, capture::Selection::Llm)? else {
    return Ok(None);
  };
  let mut content = CollectedContent {
    image_request: capture.image_request.then(ImageRequestSummary::default),
    approval_review: capture.approval_request.then(ApprovalReview::default),
    ..CollectedContent::default()
  };
  if let Some(request) = capture.request {
    match request.request_json(capture.image_request) {
      Ok(request) if capture.image_request => images::collect_request(request, &mut content),
      Ok(request) => collect_request(&request, &mut content),
      Err(error) => content.warning("request summary unavailable", error),
    }
  }
  if let Some(response) = capture.response {
    match response.response_bytes() {
      Ok(bytes) => collect_response(&bytes, &mut content),
      Err(error) => content.warning("response summary unavailable", error),
    }
  }
  Ok(Some(content))
}

fn collect_request(request: &Value, content: &mut CollectedContent) {
  if let Some(review) = &mut content.approval_review {
    review.collect_request(request);
  }
  collect_tool_definitions(request.get("tools"), content);
  match request.get("input") {
    Some(Value::Array(items)) => collect_items(items, "input", content),
    Some(input @ Value::String(_)) => push_message("user", "input", "message", input, input, content),
    _ => {}
  }
  if let Some(messages) = request.get("messages").and_then(Value::as_array) {
    collect_items(messages, "input", content);
  }
  if let Some(system) = request.get("system") {
    push_message(
      "system",
      "input",
      "message",
      system,
      &json!({"role": "system", "content": system}),
      content,
    );
  }
}

fn completed_image_event(kind: Option<&str>) -> bool {
  matches!(
    kind,
    Some("image_generation.completed" | "image_edit.completed" | "image_variation.completed")
  )
}

/// Read only usage, skipping potentially large base64 fields and intermediate frames.
pub(crate) fn saved_image_usage(
  file: &crate::days::DayFile,
  archive: &mut Option<crate::database::DayConnection>,
  id: &str,
  operation: &str,
) -> Option<ImageUsage> {
  #[derive(serde::Deserialize)]
  struct Report {
    r#type: Option<String>,
    usage: Value,
  }

  // Release live read locks before decoding. Only an immutable archive can
  // keep its day connection across requests.
  let conn = archive.take().or_else(|| file.open().ok().flatten())?;
  let response = capture::image_response(&conn, id, operation);
  *archive = (!conn.is_live()).then_some(conn);
  let bytes = response.ok()??.response_bytes().ok()?;
  let report = if bytes.trim_ascii_start().starts_with(b"{") {
    serde_json::from_slice::<Report>(&bytes).ok()?
  } else {
    std::str::from_utf8(&bytes)
      .ok()?
      .lines()
      .rev()
      .filter_map(|line| serde_json::from_str::<Report>(line.strip_prefix("data:")?.trim()).ok())
      .find(|report| completed_image_event(report.r#type.as_deref()))?
  };
  report.usage.is_object().then(|| ImageUsage::read(&report.usage))
}

fn collect_response(body: &[u8], content: &mut CollectedContent) {
  if let Ok(response) = serde_json::from_slice::<Value>(body) {
    if content.image_request.is_some() {
      images::collect_response(response, content);
    } else {
      collect_response_value(&response, content);
    }
    return;
  }

  let Ok(text) = std::str::from_utf8(body) else {
    content.warning("response summary unavailable", "body is not UTF-8 JSON or SSE");
    return;
  };
  let mut found_event = false;
  // Responses streams can contain both output_item.done and response.completed.
  // Index finals by output position so an image is never listed twice.
  let mut output = ResponseOutput::default();
  for line in text
    .lines()
    .filter_map(|line| line.strip_prefix("data:").map(str::trim))
  {
    if line == "[DONE]" {
      continue;
    }
    let Ok(event) = serde_json::from_str::<Value>(line) else {
      continue;
    };
    found_event = true;
    if content.image_request.is_some() {
      if completed_image_event(event["type"].as_str()) {
        images::collect_response(event, content);
      }
    } else {
      collect_response_event(event, &mut output, content);
    }
  }
  for item in output.items.values() {
    collect_item(item, "output", content);
  }
  // Some captures end after output_item.done. A terminal event always
  // takes precedence, including failed and incomplete responses.
  if !output.terminal {
    if let (Some(review), Some(item)) = (&mut content.approval_review, output.items.values().next_back()) {
      review.collect_decision(item);
    }
  }
  if !found_event {
    content.warning("response summary unavailable", "body is not JSON or recognized SSE");
  }
}

fn collect_response_value(response: &Value, content: &mut CollectedContent) {
  if let Some(review) = &mut content.approval_review {
    review.collect_response(response);
  }
  if let Some(output) = response.get("output").and_then(Value::as_array) {
    collect_items(output, "output", content);
  }
  if let Some(parts) = response.get("content").and_then(Value::as_array) {
    let value = json!({"role": "assistant", "content": parts});
    push_message("assistant", "output", "message", &value["content"], &value, content);
  }
  if let Some(choices) = response.get("choices").and_then(Value::as_array) {
    for message in choices.iter().filter_map(|choice| choice.get("message")) {
      collect_item(message, "output", content);
    }
  }
}

#[derive(Default)]
struct ResponseOutput {
  items: BTreeMap<u64, Value>,
  images: HashMap<String, u64>,
  terminal: bool,
}

impl ResponseOutput {
  fn next_index(&self) -> u64 {
    self.items.last_key_value().map_or(0, |(key, _)| key.saturating_add(1))
  }

  fn record(&mut self, mut index: u64, item: Value) {
    // A shortened response.completed can renumber an image. Keep its first
    // position and use the completed bytes without replacing an earlier message.
    if item["type"] == "image_generation_call" {
      let id = item["id"].as_str().filter(|id| !id.is_empty());
      if let Some(previous) = id.and_then(|id| self.images.get(id)) {
        index = *previous;
      } else if let Some(existing) = self.items.get(&index) {
        if existing["type"] != item["type"] || existing["id"] != item["id"] {
          index = self.next_index();
        }
      }
      if let Some(id) = id {
        self.images.insert(id.to_owned(), index);
      }
      if item["result"].as_str().is_some_and(|data| !data.is_empty()) {
        self.items.insert(index, item);
        return;
      }
    }
    self.items.entry(index).or_insert(item);
  }
}

fn collect_response_event(mut event: Value, output: &mut ResponseOutput, content: &mut CollectedContent) {
  match event.get("type").and_then(Value::as_str) {
    Some("response.output_item.done") => {
      let index = event["output_index"].as_u64().unwrap_or_else(|| output.next_index());
      if let Some(item) = event.get_mut("item") {
        output.record(index, item.take());
      }
    }
    Some("response.completed") => {
      output.terminal = true;
      if let Some(review) = &mut content.approval_review {
        review.collect_response(&event["response"]);
      }
      if let Some(items) = event.pointer_mut("/response/output").and_then(Value::as_array_mut) {
        for (index, item) in items.iter_mut().enumerate() {
          output.record(index as u64, item.take());
        }
      }
    }
    Some("response.failed" | "response.incomplete" | "error") => output.terminal = true,
    Some("message_stop") => {
      if let Some(message) = event.get("message") {
        collect_item(message, "output", content);
      }
    }
    _ => {}
  }
}

fn collect_items(items: &[Value], phase: &str, content: &mut CollectedContent) {
  for item in items {
    collect_item(item, phase, content);
  }
}

fn collect_item(item: &Value, phase: &str, content: &mut CollectedContent) {
  let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
  if item_type == "additional_tools" {
    collect_tool_definitions(item.get("tools"), content);
    return;
  }
  if item_type == "image_generation_call" {
    push_message_with_metadata(
      MessageMetadata {
        role: "assistant",
        phase,
        kind: item_type,
        name: None,
        call_id: item["id"].as_str(),
      },
      item
        .get("revised_prompt")
        .filter(|prompt| prompt.is_string())
        .unwrap_or(&item["status"]),
      item,
      content,
    );
    return;
  }

  let role = item.get("role").and_then(Value::as_str).or(match item_type {
    "compaction" => Some("compaction"),
    "custom_tool_call" | "function_call" | "tool_call" | "reasoning" => Some("assistant"),
    "custom_tool_call_output" | "function_call_output" | "tool_result" => Some("tool"),
    "message" => Some("assistant"),
    _ if images::is_image(item) => Some(if phase == "output" { "assistant" } else { "user" }),
    _ => None,
  });
  if let Some(role) = role {
    let kind = if item_type.is_empty() { "message" } else { item_type };
    let call_id = item
      .get("call_id")
      .or_else(|| item.get("tool_call_id"))
      .and_then(Value::as_str);
    let explicit_name = item
      .get("name")
      .or_else(|| item.pointer("/function/name"))
      .and_then(Value::as_str);
    if is_tool_call_type(item_type) {
      if let (Some(call_id), Some(name)) = (call_id, explicit_name) {
        content
          .tool_names_by_call_id
          .insert(call_id.to_string(), name.to_string());
      }
    }
    let name = explicit_name
      .map(str::to_owned)
      .or_else(|| call_id.and_then(|call_id| content.tool_names_by_call_id.get(call_id).cloned()));
    push_message_with_metadata(
      MessageMetadata {
        role,
        phase,
        kind,
        name: name.as_deref(),
        call_id,
      },
      item.get("content").unwrap_or(item),
      item,
      content,
    );
  }
}

fn push_message(
  role: &str,
  phase: &str,
  kind: &str,
  preview_value: &Value,
  value: &Value,
  content: &mut CollectedContent,
) {
  push_message_with_metadata(
    MessageMetadata {
      role,
      phase,
      kind,
      name: None,
      call_id: None,
    },
    preview_value,
    value,
    content,
  );
}

fn push_message_with_metadata(
  metadata: MessageMetadata<'_>,
  preview_value: &Value,
  value: &Value,
  content: &mut CollectedContent,
) {
  let preview = extract_text(preview_value);
  let (preview, truncated) = preview
    .as_deref()
    .map(|preview| truncate_text(preview, MAX_PREVIEW_CHARS))
    .map_or((None, false), |(preview, truncated)| (Some(preview), truncated));
  let index = content.messages.len();
  content.messages.push(CollectedMessage {
    summary: LlmMessageSummary {
      index,
      role: truncate_label(metadata.role),
      phase: metadata.phase.to_string(),
      kind: truncate_label(metadata.kind),
      name: metadata.name.map(truncate_label),
      call_id: metadata.call_id.map(truncate_label),
      preview,
      truncated,
      content_bytes: serialized_len(value),
      image_count: images::image_count(value),
    },
    value: value.clone(),
  });
}

fn collect_tool_definitions(tools: Option<&Value>, content: &mut CollectedContent) {
  let Some(tools) = tools.and_then(Value::as_array) else {
    return;
  };
  for tool in tools {
    let kind = tool.get("type").and_then(Value::as_str).unwrap_or("tool");
    let name = tool
      .get("name")
      .or_else(|| tool.pointer("/function/name"))
      .and_then(Value::as_str)
      .unwrap_or(kind);
    let description = tool
      .get("description")
      .or_else(|| tool.pointer("/function/description"))
      .and_then(Value::as_str);
    let (description, truncated) = description
      .map(|description| truncate_text(description, MAX_DESCRIPTION_CHARS))
      .map_or((None, false), |(description, truncated)| (Some(description), truncated));
    let schema = tool
      .get("parameters")
      .or_else(|| tool.get("input_schema"))
      .or_else(|| tool.pointer("/function/parameters"));
    let index = content.tool_definitions.len();
    content.tool_definitions.push(CollectedToolDefinition {
      summary: LlmToolDefinitionSummary {
        index,
        name: truncate_label(name),
        kind: truncate_label(kind),
        description,
        truncated,
        schema_bytes: schema.map(serialized_len).unwrap_or(0),
      },
      value: tool.clone(),
    });
  }
}

fn serialized_len(value: &Value) -> usize {
  if let Some(text) = value.as_str() {
    return text.len();
  }
  // Do not allocate a second copy of a base64 image just to report its size.
  struct ByteCount(usize);
  impl io::Write for ByteCount {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
      self.0 += bytes.len();
      Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
      Ok(())
    }
  }
  let mut count = ByteCount(0);
  serde_json::to_writer(&mut count, value).expect("counting JSON bytes cannot fail");
  count.0
}

fn is_tool_call_type(item_type: &str) -> bool {
  matches!(item_type, "custom_tool_call" | "function_call" | "tool_call")
}

fn extract_text(value: &Value) -> Option<String> {
  match value {
    Value::String(text) => Some(text.clone()),
    Value::Array(parts) => {
      let texts = parts.iter().filter_map(extract_text).collect::<Vec<_>>();
      (!texts.is_empty()).then(|| texts.join("\n"))
    }
    Value::Object(_) if images::is_image(value) => None,
    Value::Object(object) => [
      "text",
      "input_text",
      "output_text",
      "content",
      "output",
      "arguments",
      "input",
      "summary",
    ]
    .into_iter()
    .find_map(|field| object.get(field).and_then(extract_text)),
    _ => None,
  }
}

fn truncate_text(value: &str, limit: usize) -> (String, bool) {
  let value = value.trim();
  if value.chars().count() <= limit {
    return (value.to_string(), false);
  }
  let mut output = value.chars().take(limit).collect::<String>();
  output.push('…');
  (output, true)
}

fn truncate_label(value: &str) -> String {
  truncate_text(value, MAX_LABEL_CHARS).0
}
