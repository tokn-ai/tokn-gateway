use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsageDetails {
  pub cache_read: Option<u64>,
  pub cache_write: Option<u64>,
  pub reasoning: Option<u64>,
  // These counts are subsets of input/output. Keep missing counts distinct
  // from explicit zeroes and leave ordinary event payloads unchanged.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub input_image_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub input_text_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub output_image_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub output_text_tokens: Option<u64>,
}

impl UsageDetails {
  /// Read the two token detail objects shared by Images, Responses and
  /// Chat Completions. Never infer a missing modality from the total.
  pub fn from_openai(input: &Value, output: &Value) -> Self {
    Self {
      cache_read: input["cached_tokens"].as_u64(),
      cache_write: None,
      reasoning: output["reasoning_tokens"].as_u64(),
      input_image_tokens: input["image_tokens"].as_u64(),
      input_text_tokens: input["text_tokens"].as_u64(),
      output_image_tokens: output["image_tokens"].as_u64(),
      output_text_tokens: output["text_tokens"].as_u64(),
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageType {
  Chat,
  Responses,
  Messages,
}

impl UsageType {
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Chat => "chat",
      Self::Responses => "responses",
      Self::Messages => "messages",
    }
  }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Usage {
  /// Total prompt/input tokens (includes any cached tokens).
  pub input_tokens: Option<u64>,
  /// Completion/output tokens.
  pub output_tokens: Option<u64>,
  /// Provider-reported total tokens. This is intentionally not derived.
  pub total_tokens: Option<u64>,
  pub usage_type: Option<UsageType>,
  pub details: UsageDetails,
}
