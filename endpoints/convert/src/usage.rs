//! Best-effort `Usage` extraction from upstream LLM response bodies.
//!
//! Handles the three shapes we see in the wild:
//!
//! - **OpenAI chat completions**: `usage.{prompt_tokens, completion_tokens,
//!   prompt_tokens_details.cached_tokens,
//!   completion_tokens_details.reasoning_tokens}`
//! - **OpenAI responses / Images / Codex**: `usage.{input_tokens, output_tokens,
//!   input_tokens_details.cached_tokens,
//!   output_tokens_details.reasoning_tokens}` (also accepts the same shape
//!   nested under `/response/usage` for SSE `response.completed` frames).
//!   Both OpenAI shapes preserve image and text counts in each direction.
//! - **Anthropic** (messages / SSE `message_start`):
//!   `[message.]usage.{input_tokens, output_tokens,
//!   cache_creation_input_tokens, cache_read_input_tokens}`. Anthropic's
//!   `input_tokens` excludes cached portions, so we normalize
//!   `Usage.input_tokens` to the total (input + cache_creation + cache_read).

use serde_json::Value;
use tokn_core::usage::{Usage, UsageDetails, UsageType};

/// Extract `Usage` from an upstream response body. Returns an empty `Usage`
/// (all `None`) when no recognizable shape is found.
pub fn parse_usage_any_value(v: &Value) -> Usage {
  // Anthropic streaming shape: message.usage
  if let Some(usage) = parse_anthropic_usage(v.pointer("/message/usage")) {
    return usage;
  }
  // OpenAI Responses API SSE: response.usage
  if let Some(usage) = parse_openai_responses_usage(v.pointer("/response/usage")) {
    return usage;
  }
  // Top-level "usage" appears in multiple APIs, so detect first and then
  // dispatch to the matching parser rather than relying on parser order.
  match detect_usage_type(v.pointer("/usage")) {
    Some(UsageType::Chat) => {
      if let Some(usage) = parse_openai_chat_usage(v.pointer("/usage")) {
        return usage;
      }
    }
    Some(UsageType::Responses) => {
      if let Some(usage) = parse_openai_responses_usage(v.pointer("/usage")) {
        return usage;
      }
    }
    Some(UsageType::Messages) => {
      if let Some(usage) = parse_anthropic_usage(v.pointer("/usage")) {
        return usage;
      }
    }
    None => {}
  }
  // Fallbacks for odd mixed shapes.
  if let Some(usage) = parse_openai_chat_usage(v.pointer("/usage")) {
    return usage;
  }
  if let Some(usage) = parse_openai_responses_usage(v.pointer("/usage")) {
    return usage;
  }
  // Could be Anthropic-style at top-level "usage" too
  if let Some(usage) = parse_anthropic_usage(v.pointer("/usage")) {
    return usage;
  }
  Usage::default()
}

/// `true` when any field on `usage` carries a value.
pub fn usage_has_any(usage: &Usage) -> bool {
  usage.total_tokens.is_some() || has_directional_usage(usage)
}

// A total alone does not establish which API produced a top-level usage block.
fn has_directional_usage(usage: &Usage) -> bool {
  usage.input_tokens.is_some() || usage.output_tokens.is_some() || usage.details != UsageDetails::default()
}

/// Extract one usage observation from parsed response JSON.
///
/// Missing figures do not produce an observation. Zero and partial figures
/// remain meaningful; callers emit observations as supplied rather than
/// summing them or suppressing repeated snapshots.
pub fn observed_usage(value: &Value) -> Option<Usage> {
  let usage = parse_usage_any_value(value);
  usage_has_any(&usage).then_some(usage)
}

/// Best-effort usage observation from a buffered JSON body. Invalid JSON and
/// unrecognized usage shapes do not produce an observation.
pub fn observed_usage_json(bytes: &[u8]) -> Option<Usage> {
  let value = serde_json::from_slice(bytes).ok()?;
  observed_usage(&value)
}

fn ptr_u64(v: Option<&Value>, path: &str) -> Option<u64> {
  v.and_then(|value| value.pointer(path)).and_then(Value::as_u64)
}

fn detect_usage_type(u: Option<&Value>) -> Option<UsageType> {
  let u = u?;
  if has_anthropic_usage_markers(u) {
    return Some(UsageType::Messages);
  }
  if ptr_u64(Some(u), "/prompt_tokens").is_some() || ptr_u64(Some(u), "/completion_tokens").is_some() {
    return Some(UsageType::Chat);
  }
  if ptr_u64(Some(u), "/input_tokens").is_some() || ptr_u64(Some(u), "/output_tokens").is_some() {
    return Some(UsageType::Responses);
  }
  None
}

fn has_anthropic_usage_markers(u: &Value) -> bool {
  ptr_u64(Some(u), "/cache_creation_input_tokens").is_some() || ptr_u64(Some(u), "/cache_read_input_tokens").is_some()
}

/// Parse OpenAI chat-completions usage block.
fn parse_openai_chat_usage(u: Option<&Value>) -> Option<Usage> {
  let u = u?;
  let usage = Usage {
    input_tokens: u["prompt_tokens"].as_u64(),
    output_tokens: u["completion_tokens"].as_u64(),
    total_tokens: u["total_tokens"].as_u64(),
    usage_type: Some(UsageType::Chat),
    details: UsageDetails::from_openai(&u["prompt_tokens_details"], &u["completion_tokens_details"]),
  };
  has_directional_usage(&usage).then_some(usage)
}

/// Parse OpenAI Responses, Images and Codex usage blocks.
fn parse_openai_responses_usage(u: Option<&Value>) -> Option<Usage> {
  let u = u?;
  let usage = Usage {
    input_tokens: u["input_tokens"].as_u64(),
    output_tokens: u["output_tokens"].as_u64(),
    total_tokens: u["total_tokens"].as_u64(),
    usage_type: Some(UsageType::Responses),
    details: UsageDetails::from_openai(&u["input_tokens_details"], &u["output_tokens_details"]),
  };
  has_directional_usage(&usage).then_some(usage)
}

/// Parse Anthropic-style usage block. Recognized by presence of any
/// `cache_*_input_tokens` field. Normalizes `Usage.input_tokens` to the
/// total (input + cache_creation + cache_read) since Anthropic's
/// `input_tokens` excludes cached content.
fn parse_anthropic_usage(u: Option<&Value>) -> Option<Usage> {
  let raw_input = ptr_u64(u, "/input_tokens");
  let cache_write = ptr_u64(u, "/cache_creation_input_tokens");
  let cache_read = ptr_u64(u, "/cache_read_input_tokens");
  // Require at least one Anthropic-specific marker.
  if !has_anthropic_usage_markers(u?) {
    return None;
  }
  let output_tokens = ptr_u64(u, "/output_tokens");
  let total_input = match (raw_input, cache_write, cache_read) {
    (None, None, None) => None,
    (a, b, c) => Some(a.unwrap_or(0) + b.unwrap_or(0) + c.unwrap_or(0)),
  };
  Some(Usage {
    input_tokens: total_input,
    output_tokens,
    total_tokens: ptr_u64(u, "/total_tokens"),
    usage_type: Some(UsageType::Messages),
    details: UsageDetails {
      cache_read,
      cache_write,
      ..Default::default()
    },
  })
}

/// Convenience: parse a JSON byte slice and extract usage. Returns
/// `Usage::default()` on parse error or unrecognized shape.
pub fn parse_usage_any_json(bytes: &[u8]) -> Usage {
  let v: Value = match serde_json::from_slice(bytes) {
    Ok(v) => v,
    Err(_) => return Usage::default(),
  };
  parse_usage_any_value(&v)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn parses_openai_chat_usage() {
    let v = json!({ "usage": { "prompt_tokens": 11, "completion_tokens": 22 }});
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(11));
    assert_eq!(u.output_tokens, Some(22));
    assert_eq!(u.total_tokens, None);
    assert_eq!(u.usage_type, Some(UsageType::Chat));
    assert_eq!(u.details.cache_read, None);
    assert_eq!(u.details.cache_write, None);
    assert_eq!(u.details.reasoning, None);
  }

  #[test]
  fn parses_responses_usage_shape() {
    let v = json!({ "usage": { "input_tokens": 5, "output_tokens": 7 }});
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(5));
    assert_eq!(u.output_tokens, Some(7));
    assert_eq!(u.total_tokens, None);
    assert_eq!(u.usage_type, Some(UsageType::Responses));
  }

  #[test]
  fn parses_anthropic_message_start_nested_usage() {
    // Anthropic input_tokens excludes cache portions; total = 9 + 4 + 2 = 15
    let v = json!({
        "type": "message_start",
        "message": { "usage": {
          "input_tokens": 9,
          "output_tokens": 1,
          "cache_creation_input_tokens": 4,
          "cache_read_input_tokens": 2
        }}
    });
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(15));
    assert_eq!(u.output_tokens, Some(1));
    assert_eq!(u.total_tokens, None);
    assert_eq!(u.usage_type, Some(UsageType::Messages));
    assert_eq!(u.details.cache_read, Some(2));
    assert_eq!(u.details.cache_write, Some(4));
  }

  #[test]
  fn parses_responses_response_completed_nested_usage() {
    let v = json!({
        "type": "response.completed",
        "response": { "usage": { "input_tokens": 3, "output_tokens": 4 }}
    });
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(3));
    assert_eq!(u.output_tokens, Some(4));
    assert_eq!(u.total_tokens, None);
    assert_eq!(u.usage_type, Some(UsageType::Responses));
  }

  #[test]
  fn parses_openai_cached_and_reasoning_tokens() {
    let v = json!({ "usage": {
      "prompt_tokens": 100,
      "completion_tokens": 50,
      "prompt_tokens_details": { "cached_tokens": 30 },
      "completion_tokens_details": { "reasoning_tokens": 20 }
    }});
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(100));
    assert_eq!(u.output_tokens, Some(50));
    assert_eq!(u.total_tokens, None);
    assert_eq!(u.usage_type, Some(UsageType::Chat));
    assert_eq!(u.details.cache_read, Some(30));
    assert_eq!(u.details.cache_write, None);
    assert_eq!(u.details.reasoning, Some(20));
  }

  #[test]
  fn parses_codex_usage_details_shape() {
    let v = json!({ "usage": {
      "input_tokens": 35973,
      "input_tokens_details": { "cached_tokens": 34176 },
      "output_tokens": 989,
      "output_tokens_details": { "reasoning_tokens": 11 },
      "total_tokens": 36962
    }});
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(35973));
    assert_eq!(u.output_tokens, Some(989));
    assert_eq!(u.total_tokens, Some(36962));
    assert_eq!(u.usage_type, Some(UsageType::Responses));
    assert_eq!(u.details.cache_read, Some(34176));
    assert_eq!(u.details.cache_write, None);
    assert_eq!(u.details.reasoning, Some(11));
  }

  #[test]
  fn preserves_image_and_text_breakdowns_for_buffered_and_streamed_usage() {
    let usage = json!({
      "input_tokens": 15,
      "input_tokens_details": { "image_tokens": 12, "text_tokens": 3 },
      "output_tokens": 5,
      "output_tokens_details": { "image_tokens": 5, "text_tokens": 0 },
      "total_tokens": 20
    });
    let input = json!({ "usage": usage });
    let observed = observed_usage_json(&serde_json::to_vec(&input).unwrap()).unwrap();
    assert_eq!(observed.usage_type, Some(UsageType::Responses));
    assert_eq!(observed.input_tokens, Some(15));
    assert_eq!(observed.output_tokens, Some(5));
    assert_eq!(observed.total_tokens, Some(20));
    assert_eq!(observed.details.input_image_tokens, Some(12));
    assert_eq!(observed.details.input_text_tokens, Some(3));
    assert_eq!(observed.details.output_image_tokens, Some(5));
    assert_eq!(observed.details.output_text_tokens, Some(0));
    for frame in [
      json!({ "type": "image_edit.completed", "usage": usage }),
      json!({ "type": "response.completed", "response": input }),
    ] {
      assert_eq!(observed_usage(&frame).as_ref(), Some(&observed));
    }
  }

  #[test]
  fn preserves_sparse_modality_details_without_inventing_totals() {
    let usage = observed_usage(&json!({ "usage": {
      "input_tokens_details": { "image_tokens": 0, "text_tokens": -1 },
      "output_tokens_details": { "image_tokens": "9" }
    }}))
    .unwrap();
    assert_eq!(usage.input_tokens, None);
    assert_eq!(usage.output_tokens, None);
    assert_eq!(usage.total_tokens, None);
    assert_eq!(usage.details.input_image_tokens, Some(0));
    assert_eq!(usage.details.input_text_tokens, None);
    assert_eq!(usage.details.output_image_tokens, None);
    assert_eq!(usage.details.output_text_tokens, None);

    let chat = observed_usage(&json!({ "usage": {
      "prompt_tokens": 20,
      "prompt_tokens_details": { "image_tokens": 4, "cached_tokens": 2 },
      "completion_tokens_details": { "text_tokens": 6 }
    }}))
    .unwrap();
    assert_eq!(chat.usage_type, Some(UsageType::Chat));
    assert_eq!(chat.details.cache_read, Some(2));
    assert_eq!(chat.details.input_image_tokens, Some(4));
    assert_eq!(chat.details.input_text_tokens, None);
    assert_eq!(chat.details.output_text_tokens, Some(6));
  }

  #[test]
  fn top_level_anthropic_usage_is_detected_before_openai_responses() {
    let v = json!({
      "type": "message_delta",
      "usage": {
        "cache_creation_input_tokens": 0,
        "cache_read_input_tokens": 0,
        "input_tokens": 8,
        "output_tokens": 23
      }
    });
    let u = parse_usage_any_value(&v);
    assert_eq!(u.input_tokens, Some(8));
    assert_eq!(u.output_tokens, Some(23));
    assert_eq!(u.usage_type, Some(UsageType::Messages));
    assert_eq!(u.details.cache_read, Some(0));
    assert_eq!(u.details.cache_write, Some(0));
  }

  #[test]
  fn returns_default_on_unknown_shape() {
    let v = json!({ "foo": "bar" });
    let u = parse_usage_any_value(&v);
    assert!(!usage_has_any(&u));
  }

  #[test]
  fn json_helper_handles_invalid_input() {
    let u = parse_usage_any_json(b"not json");
    assert!(!usage_has_any(&u));
  }

  #[test]
  fn observations_ignore_missing_or_unrecognized_usage() {
    for value in [Value::Null, json!({"usage":{}}), json!({"usage":{"prompt_tokens":"7"}})] {
      assert_eq!(observed_usage(&value), None);
    }
    assert_eq!(observed_usage_json(b"not json"), None);
    assert_eq!(observed_usage_json(b"{}"), None);
  }

  #[test]
  fn observations_preserve_zero_and_partial_figures() {
    let zero = observed_usage_json(br#"{"usage":{"prompt_tokens":0,"completion_tokens":0,"total_tokens":0}}"#)
      .expect("zero token counts are still reported usage");
    assert_eq!(zero.input_tokens, Some(0));
    assert_eq!(zero.output_tokens, Some(0));
    assert_eq!(zero.total_tokens, Some(0));
    assert_eq!(zero.usage_type, Some(UsageType::Chat));

    let partial = observed_usage(&json!({"type":"message_delta","usage":{"output_tokens":5}})).unwrap();
    assert_eq!(partial.input_tokens, None);
    assert_eq!(partial.output_tokens, Some(5));
    assert_eq!(partial.total_tokens, None);
    // Preserve the established best-effort parser's treatment of an ambiguous
    // input/output shape; this helper does not add endpoint inference.
    assert_eq!(partial.usage_type, Some(UsageType::Responses));

    let input = observed_usage(&json!({"message":{"usage":{"input_tokens":3,"cache_read_input_tokens":0}}})).unwrap();
    assert_eq!(input.input_tokens, Some(3));
    assert_eq!(input.output_tokens, None);
    assert_eq!(input.details.cache_read, Some(0));
    assert_eq!(input.usage_type, Some(UsageType::Messages));
  }
}
