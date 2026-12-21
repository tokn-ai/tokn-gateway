//! Images API captures. Only allowlisted text and usage fields enter the
//! summary. Each input, mask or result keeps its own lazy message index.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokn_core::usage::UsageDetails;

use super::{truncate_label, truncate_text, CollectedContent, CollectedMessage, LlmMessageSummary, MAX_PREVIEW_CHARS};

const MAX_PROMPT_CHARS: usize = 32_000;
pub(super) const MAX_IMAGE_ITEMS: usize = 128;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ImageRequestSummary {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub prompt: Option<String>,
  pub prompt_truncated: bool,
  #[serde(flatten)]
  pub settings: ImageSettings,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub n: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub response: Option<ImageSettings>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub usage: Option<ImageUsage>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ImageSettings {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub model: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub quality: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub size: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub background: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub output_format: Option<String>,
}

impl ImageSettings {
  fn read(value: &Value) -> Self {
    let label = |key: &str| value[key].as_str().map(truncate_label);
    Self {
      model: label("model"),
      quality: label("quality"),
      size: label("size"),
      background: label("background"),
      output_format: label("output_format"),
    }
  }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImageUsage {
  #[serde(alias = "input", skip_serializing_if = "Option::is_none")]
  pub input_tokens: Option<u64>,
  #[serde(alias = "output", skip_serializing_if = "Option::is_none")]
  pub output_tokens: Option<u64>,
  #[serde(alias = "total", skip_serializing_if = "Option::is_none")]
  pub total_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub input_image_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub input_text_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub output_image_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub output_text_tokens: Option<u64>,
}

impl ImageUsage {
  pub(super) fn read(value: &Value) -> Self {
    let details = UsageDetails::from_openai(&value["input_tokens_details"], &value["output_tokens_details"]);
    Self {
      input_tokens: value["input_tokens"].as_u64(),
      output_tokens: value["output_tokens"].as_u64(),
      total_tokens: value["total_tokens"].as_u64(),
      input_image_tokens: details.input_image_tokens,
      input_text_tokens: details.input_text_tokens,
      output_image_tokens: details.output_image_tokens,
      output_text_tokens: details.output_text_tokens,
    }
  }
}

pub(super) fn collect_request(mut request: Value, content: &mut CollectedContent) {
  let Some(summary) = content.image_request.as_mut() else {
    return;
  };
  summary.settings = ImageSettings::read(&request);
  summary.n = request["n"].as_u64();
  if let Some(prompt) = request["prompt"].as_str() {
    let (prompt, truncated) = truncate_text(prompt, MAX_PROMPT_CHARS);
    summary.prompt = Some(prompt);
    summary.prompt_truncated = truncated;
  }
  for (key, kind) in [
    ("images", "image_input"),
    ("image", "image_input"),
    ("mask", "image_mask"),
  ] {
    if let Some(item) = request.get_mut(key) {
      collect_images(item.take(), kind, content);
    }
  }
}

pub(super) fn collect_response(mut response: Value, content: &mut CollectedContent) {
  let Some(summary) = content.image_request.as_mut() else {
    return;
  };
  let settings = ImageSettings::read(&response);
  if settings != ImageSettings::default() {
    summary.response = Some(settings);
  }
  if response["usage"].is_object() {
    summary.usage = Some(ImageUsage::read(&response["usage"]));
  }
  if let Some(data) = response.get_mut("data") {
    collect_images(data.take(), "image_output", content);
  } else if response.get("b64_json").is_some() || response.get("url").is_some() {
    // A completed Images API stream puts the result directly on the event.
    collect_images(response, "image_output", content);
  }
}

fn collect_images(items: Value, kind: &str, content: &mut CollectedContent) {
  let items = match items {
    Value::Array(items) => items,
    item => vec![item],
  };
  let output = kind == "image_output";
  for item in items.into_iter().filter(|item| item.is_object() || item.is_string()) {
    let index = content.messages.len();
    if index >= MAX_IMAGE_ITEMS {
      content.warning("image summary truncated", "too many image entries");
      return;
    }
    let (preview, truncated) = item["revised_prompt"]
      .as_str()
      .map(|text| truncate_text(text, MAX_PREVIEW_CHARS))
      .map_or((None, false), |(text, truncated)| (Some(text), truncated));
    content.messages.push(CollectedMessage {
      summary: LlmMessageSummary {
        index,
        role: if output { "assistant" } else { "user" }.into(),
        phase: if output { "output" } else { "input" }.into(),
        kind: kind.into(),
        name: None,
        call_id: None,
        preview,
        truncated,
        content_bytes: super::serialized_len(&item),
        image_count: Some(1),
      },
      value: item,
    });
  }
}

pub(super) fn is_image(part: &Value) -> bool {
  matches!(
    part["type"].as_str(),
    Some("image" | "image_url" | "input_image" | "output_image" | "image_generation_call" | "computer_screenshot")
  )
}

pub(super) fn image_count(item: &Value) -> Option<usize> {
  if item["type"] == "computer_call_output" && item["output"]["type"] == "computer_screenshot" {
    let output = &item["output"];
    return ["image_url", "file_id"]
      .iter()
      .any(|key| output[*key].as_str().is_some_and(|v| !v.trim().is_empty()))
      .then_some(1);
  }
  if is_image(item) {
    return Some(1);
  }
  let parts = item
    .get("content")
    .filter(|value| !value.is_null())
    .or_else(|| item.get("output"))
    .unwrap_or(item)
    .as_array()?;
  let count = parts
    .iter()
    .map(|part| {
      if part["type"] == "tool_result" {
        part["content"]
          .as_array()
          .map_or(0, |children| children.iter().filter(|child| is_image(child)).count())
      } else {
        usize::from(is_image(part))
      }
    })
    .sum();
  (count > 0).then_some(count)
}
