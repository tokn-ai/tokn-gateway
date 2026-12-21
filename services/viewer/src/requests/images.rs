use rusqlite::{functions::FunctionFlags, Connection};
use serde_json::Value;
use tokn_core::{endpoint::llm_operation, request_classification::has_image_input_usage};

use super::RequestOperation;
use crate::{schema::RequestSchema, Result};

/// Image tokens include replayed history. Only older recordings without an
/// active input flag need the usage fallback.
pub(super) fn is_image_understanding(label: Option<&str>, params: &Value, usage: &Value) -> bool {
  let purpose = &params["request_classification"]["purpose"];
  if purpose == "compaction" {
    return false;
  }
  params["active_image_input"].as_bool().unwrap_or_else(|| {
    purpose == "image_understanding"
      || (purpose.is_null() && has_image_input_usage(label, usage["input_image_tokens"].as_u64()))
  })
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
    _ if is_image_understanding(label, params, usage) => Some(("image_understanding", false)),
    _ => None,
  }
}

pub(super) enum ContentFilter {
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
) -> Result<()> {
  let identity = if schema.is_split() {
    "c.endpoint, m.model, m.provider_id, d.inbound_req_url, u.outbound_req_url"
  } else {
    "endpoint, model, provider_id, inbound_req_url, outbound_req_url"
  };
  let metadata = if schema.has_params_json() {
    // Unclassified rows still need the active input flag when usage includes
    // image input tokens. Skip parsing params on ordinary text requests.
    "CASE WHEN m.params_json LIKE '%request_classification%' OR m.usage_json LIKE '%input_image_tokens%'
          THEN m.params_json END,
     CASE WHEN m.usage_json LIKE '%image%' THEN m.usage_json END"
  } else {
    "NULL, NULL"
  };
  // Older requests may identify the protocol only in usage.kind.
  let kind = if schema.has_params_json() && matches!(filter, ContentFilter::Text) {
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
      let usage = json(6);
      let label = llm_operation(
        text(0),
        text(7).or_else(|| usage["kind"].as_str()),
        routed,
        text(3),
        text(4),
      );
      let image = image_operation(label, &json(5), &usage).is_some();
      Ok(match filter {
        ContentFilter::Image => image,
        ContentFilter::Text => {
          !image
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
