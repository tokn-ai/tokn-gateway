use crate::{
  days::request_day_files,
  schema::RequestSchema,
  value::{serialize_i64_as_string, sqlite_status},
  Result,
};
use rusqlite::Connection;
use serde::Serialize;
use std::{path::Path, time::Duration};
use tokn_persistence::request_archive::{INBOUND_RESPONSE_SLOT, OUTBOUND_REQUEST_SLOT};

/// A history row for the live monitor. Missing completion data does not imply
/// that the worker is still handling this request.
#[derive(Debug, Serialize)]
pub struct RecentRequest {
  pub day: String,
  #[serde(serialize_with = "serialize_i64_as_string")]
  pub row_id: i64,
  pub request_id: String,
  pub started_at_ms: i64,
  pub elapsed_ms: Option<u64>,
  pub endpoint: Option<String>,
  pub account_id: Option<String>,
  pub provider_id: Option<String>,
  pub model: Option<String>,
  pub status: Option<u16>,
  pub failed: bool,
  pub input_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
  pub cached_tokens: Option<u64>,
  pub total_tokens: Option<u64>,
  pub sent_bytes: Option<u64>,
  pub received_bytes: Option<u64>,
}

/// Read a bounded window across the two newest live databases, including
/// across midnight. Polling never restores archives or reconstructs bodies.
pub fn recent_requests(requests_dir: &Path, limit: usize) -> Result<Vec<RecentRequest>> {
  let limit = limit.min(crate::MAX_LIMIT);
  let mut requests = Vec::new();
  let mut opened = 0;
  for file in request_day_files(requests_dir)? {
    if requests.len() >= limit || opened == 2 {
      break;
    }
    let Some(conn) = file.open_raw(Duration::from_millis(100))? else {
      continue;
    };
    opened += 1;
    requests.extend(read_recent(&conn, &file.day, limit - requests.len())?);
  }
  Ok(requests)
}

fn read_recent(conn: &Connection, day: &str, limit: usize) -> Result<Vec<RecentRequest>> {
  let schema = RequestSchema::read(conn)?;
  let row_id = schema.row_id_column();
  let request_id = if schema.is_split() {
    "request_id"
  } else {
    schema.legacy_request_id_sql()
  };
  let error = if schema.has_request_id() {
    "request_error"
  } else {
    "NULL"
  };
  let metrics = if schema.has_params_json() {
    "CASE WHEN json_valid(ctx_json) THEN json_extract(ctx_json, '$.latency_ms') END,
     usage_json"
  } else if schema.is_split() {
    "latency_ms, json_object('input', input_tok, 'output', output_tok, 'cache_read', cached_tok)"
  } else {
    "latency_ms, NULL"
  };
  let indexed = tokn_persistence::requests::bodies::has_body_store(conn)?;
  let size = |slot: u8, column: &str| {
    if indexed {
      format!(
        "COALESCE((SELECT o.size FROM request_bodies b JOIN body_objects o ON o.hash = b.body_hash
                        WHERE b.request_id = r.request_id AND b.slot = {slot}), octet_length({column}))"
      )
    } else {
      format!("octet_length({column})")
    }
  };
  let sent = size(OUTBOUND_REQUEST_SLOT, "outbound_req_body");
  let received = size(INBOUND_RESPONSE_SLOT, "inbound_resp_body");
  // Opaque passthrough paths may contain user data. Only show known operation labels.
  let mut stmt = conn.prepare(&format!(
    "SELECT {row_id}, {request_id}, ts,
            CASE WHEN endpoint IN ('responses', 'chat_completions', 'messages') THEN endpoint END,
            account_id, provider_id, model,
            COALESCE(inbound_resp_status, outbound_resp_status, status),
            {error} IS NOT NULL OR status >= 400 OR inbound_resp_status >= 400 OR outbound_resp_status >= 400,
            {metrics}, {sent}, {received}
     FROM requests r ORDER BY ts DESC, {row_id} DESC LIMIT ?1"
  ))?;
  let rows = stmt.query_map([limit as i64], |row| {
    let unsigned = |index: usize| row.get_ref(index).ok()?.as_i64().ok()?.try_into().ok();
    let usage: serde_json::Value = row
      .get_ref(10)?
      .as_str()
      .ok()
      .and_then(|text| serde_json::from_str(text).ok())
      .unwrap_or_default();
    Ok(RecentRequest {
      day: day.to_owned(),
      row_id: row.get(0)?,
      request_id: row.get(1)?,
      started_at_ms: schema.normalized_timestamp(row.get(2)?),
      endpoint: row.get(3)?,
      account_id: row.get(4)?,
      provider_id: row.get(5)?,
      model: row.get(6)?,
      status: sqlite_status(row.get(7)?),
      failed: row.get::<_, Option<bool>>(8)?.unwrap_or_default(),
      elapsed_ms: unsigned(9),
      input_tokens: usage["input"].as_u64(),
      output_tokens: usage["output"].as_u64(),
      cached_tokens: usage["cache_read"].as_u64(),
      total_tokens: usage["total"].as_u64(),
      sent_bytes: unsigned(11),
      received_bytes: unsigned(12),
    })
  })?;
  Ok(rows.collect::<rusqlite::Result<_>>()?)
}
