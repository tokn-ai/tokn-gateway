use rusqlite::{functions::FunctionFlags, Connection};
use serde_json::Value;
use tokn_core::{endpoint::llm_operation, request_classification::ImageInputCounts};

use super::RequestOperation;
use crate::{schema::RequestSchema, Result};

/// Edits and variations take an image by definition. Conversation token
/// counts and legacy purpose labels can describe the entire replayed history.
pub(crate) fn has_image_input(label: Option<&str>, params: &Value) -> bool {
  matches!(label, Some("images_edits" | "images_variations"))
    || (label != Some("responses_compact") && confirmed_input(params))
}

fn confirmed_input(params: &Value) -> bool {
  params["active_image_input"] == true && params["request_classification"]["purpose"] != "compaction"
}

pub(super) fn image_input_counts(params: &Value) -> Option<ImageInputCounts> {
  if !confirmed_input(params) {
    return None;
  }
  let counts: ImageInputCounts = serde_json::from_value(params.get("image_input")?.clone()).ok()?;
  (!counts.is_empty()).then_some(counts)
}

/// Shared by Trends and Investigate. Only direct image endpoints can recover
/// missing usage from a saved response. Conversation images use recorded metadata.
pub(crate) fn image_operation(
  label: Option<&'static str>,
  params: &Value,
  usage: &Value,
) -> Option<(&'static str, bool)> {
  let purpose = &params["request_classification"]["purpose"];
  match label {
    Some(name @ ("images_edits" | "images_generations" | "images_variations")) => Some((name, true)),
    Some("responses" | "chat_completions" | "messages")
      if usage["output_image_tokens"].as_u64().is_some_and(|n| n > 0) && purpose != "compaction" =>
    {
      Some(("images_generations", false))
    }
    _ => None,
  }
}

pub(super) enum ContentFilter {
  Any,
  Image,
  Text,
}

/// Keep the image and text predicates disjoint, including image operations
/// carried over an ordinary conversation endpoint.
pub(super) fn append_content_filter(
  conn: &Connection,
  sql: &mut String,
  schema: RequestSchema,
  filter: ContentFilter,
  require_input: bool,
) -> Result<()> {
  let identity = if schema.is_split() {
    "c.endpoint, m.model, m.provider_id, d.inbound_req_url, u.outbound_req_url"
  } else {
    "endpoint, model, provider_id, inbound_req_url, outbound_req_url"
  };
  let metadata = if schema.has_params_json() {
    // Skip parsing ordinary usage and params while scanning sparse days.
    // A compaction can carry image tokens without generating an image.
    "CASE WHEN m.params_json LIKE '%request_classification%' THEN m.params_json
          WHEN json_valid(m.params_json) THEN
            CASE WHEN json_type(m.params_json, '$.active_image_input') = 'true' THEN m.params_json END
     END,
     CASE WHEN m.usage_json LIKE '%output_image_tokens%' THEN m.usage_json END"
  } else {
    "NULL, NULL"
  };
  // Older requests may identify the protocol only in usage.kind.
  let kind = if schema.has_params_json() {
    "CASE WHEN json_valid(m.usage_json) THEN json_extract(m.usage_json, '$.kind') END"
  } else {
    "NULL"
  };
  sql.push_str(&format!(" AND tokn_matches_content({identity}, {metadata}, {kind})"));
  conn.create_scalar_function(
    "tokn_matches_content",
    8,
    FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS,
    move |ctx| {
      let text = |i| ctx.get_raw(i).as_str().ok();
      let json = |i| {
        text(i)
          .and_then(|s| serde_json::from_str::<Value>(s).ok())
          .unwrap_or_default()
      };
      let routed = [text(1), text(2)].into_iter().flatten().any(|s| !s.trim().is_empty());
      let label = llm_operation(text(0), text(7), routed, text(3), text(4));
      let params = json(5);
      if require_input && !has_image_input(label, &params) {
        return Ok(false);
      }
      let image = || image_operation(label, &params, &json(6)).is_some();
      Ok(match filter {
        ContentFilter::Any => true,
        ContentFilter::Image => image(),
        ContentFilter::Text => {
          !image()
            && matches!(
              label,
              Some("responses" | "responses_compact" | "chat_completions" | "messages")
            )
            && RequestOperation::from_metadata(text(0), text(1), text(3)).is_none()
        }
      })
    },
  )?;
  Ok(())
}
