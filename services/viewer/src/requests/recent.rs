use crate::{
  days::request_day_files,
  schema::RequestSchema,
  value::{serialize_i64_as_string, sqlite_status},
  Result,
};
use rusqlite::{params_from_iter, types::Value, Connection};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path, time::Duration};
use tokn_core::endpoint::llm_operation;
use tokn_core::request_classification::has_image_input_usage;
use tokn_persistence::request_archive::{INBOUND_RESPONSE_SLOT, OUTBOUND_REQUEST_SLOT};
use tokn_persistence::requests::day_key;

const READ_TIMEOUT: Duration = Duration::from_millis(100);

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
  pub compaction: Option<bool>,
  pub image_understanding: Option<bool>,
  pub priority: Option<bool>,
  pub status: Option<u16>,
  pub failed: bool,
  pub input_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
  pub input_image_tokens: Option<u64>,
  pub input_text_tokens: Option<u64>,
  pub output_image_tokens: Option<u64>,
  pub output_text_tokens: Option<u64>,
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
    let Some(conn) = file.open_raw(READ_TIMEOUT)? else {
      continue;
    };
    opened += 1;
    requests.extend(read_recent(
      &conn,
      &file.day,
      Selection::Latest(limit - requests.len()),
    )?);
  }
  Ok(requests)
}

/// Read every saved attempt started in the inclusive time window, newest
/// first, without restoring archives. Older active start times let the caller
/// link long streams to saved rows. Several attempts can share a timestamp,
/// so the caller must also match the request ID before using those rows.
pub fn requests_in_window(
  requests_dir: &Path,
  since_ms: i64,
  now_ms: i64,
  active_starts_ms: &[i64],
) -> Result<Vec<RecentRequest>> {
  if since_ms > now_ms {
    return Ok(Vec::new());
  }
  let day = |ms: i64| day_key(ms.div_euclid(1_000));
  let first = day(since_ms);
  let last = day(now_ms);
  let mut older = BTreeMap::<String, Vec<i64>>::new();
  for &start in active_starts_ms {
    if start < since_ms {
      older.entry(day(start)).or_default().push(start);
    }
  }
  let mut requests = Vec::new();
  for file in request_day_files(requests_dir)? {
    let starts = older.remove(&file.day).unwrap_or_default();
    if starts.is_empty() && (file.day < first || file.day > last) {
      continue;
    }
    if let Some(conn) = file.open_raw(READ_TIMEOUT)? {
      let selection = Selection::Window {
        since_ms,
        now_ms,
        starts,
      };
      requests.extend(read_recent(&conn, &file.day, selection)?);
    }
  }
  Ok(requests)
}

enum Selection {
  Latest(usize),
  Window {
    since_ms: i64,
    now_ms: i64,
    starts: Vec<i64>,
  },
}

fn read_recent(conn: &Connection, day: &str, selection: Selection) -> Result<Vec<RecentRequest>> {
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
  let params = if schema.has_params_json() {
    "params_json"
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
  let mut sql = format!(
    "SELECT {row_id}, {request_id}, ts, endpoint, account_id, provider_id, model,
            COALESCE(inbound_resp_status, outbound_resp_status, status),
            {error} IS NOT NULL OR status >= 400 OR inbound_resp_status >= 400 OR outbound_resp_status >= 400,
            {metrics}, {sent}, {received}, inbound_req_url, outbound_req_url, {params}
     FROM requests r"
  );
  let order = format!(" ORDER BY ts DESC, {row_id} DESC");
  let mut values = Vec::new();
  match selection {
    Selection::Latest(limit) => {
      sql.push_str(&order);
      sql.push_str(" LIMIT ?");
      values.push(Value::Integer(limit as i64));
    }
    Selection::Window {
      since_ms,
      now_ms,
      mut starts,
    } => {
      // Convert the bounds rather than scaling ts in SQL so the timestamp
      // index also works on databases that store whole seconds.
      let unit = schema.timestamp_unit_ms();
      let lower = since_ms.div_euclid(unit) + i64::from(since_ms.rem_euclid(unit) != 0);
      sql.push_str(" WHERE ts BETWEEN ? AND ?");
      values.extend([Value::Integer(lower), Value::Integer(now_ms.div_euclid(unit))]);
      starts.retain(|ts| ts % unit == 0);
      if !starts.is_empty() {
        for ts in &mut starts {
          *ts /= unit;
        }
        sql.push_str(" OR ts IN (SELECT value FROM json_each(?))");
        values.push(Value::Text(serde_json::json!(starts).to_string()));
      }
      sql.push_str(&order);
    }
  }
  let mut stmt = conn.prepare(&sql)?;
  let rows = stmt.query_map(params_from_iter(values), |row| {
    let unsigned = |index: usize| row.get_ref(index).ok()?.as_i64().ok()?.try_into().ok();
    let text = |index: usize| row.get_ref(index).ok()?.as_str().ok();
    let json = |index| {
      text(index)
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .unwrap_or_default()
    };
    let usage = json(10);
    let params = json(15);
    let provider_id: Option<String> = row.get(5)?;
    let model: Option<String> = row.get(6)?;
    let has_route_identity = [provider_id.as_deref(), model.as_deref()]
      .into_iter()
      .flatten()
      .any(|value| !value.trim().is_empty());
    // Opaque endpoints and URLs may contain user data. Only a recognized
    // operation label can leave the viewer in a Live summary.
    let endpoint = llm_operation(text(3), usage["kind"].as_str(), has_route_identity, text(13), text(14));
    let purpose = &params["request_classification"]["purpose"];
    let image_understanding = purpose == "image_understanding"
      || (purpose.is_null() && has_image_input_usage(endpoint, usage["input_image_tokens"].as_u64()));
    Ok(RecentRequest {
      day: day.to_owned(),
      row_id: row.get(0)?,
      request_id: row.get(1)?,
      started_at_ms: schema.normalized_timestamp(row.get(2)?),
      endpoint: endpoint.map(str::to_owned),
      account_id: row.get(4)?,
      provider_id,
      model,
      compaction: (purpose == "compaction").then_some(true),
      image_understanding: image_understanding.then_some(true),
      priority: params["priority"].as_bool(),
      status: sqlite_status(row.get(7)?),
      failed: row.get::<_, Option<bool>>(8)?.unwrap_or_default(),
      elapsed_ms: unsigned(9),
      input_tokens: usage["input"].as_u64(),
      output_tokens: usage["output"].as_u64(),
      input_image_tokens: usage["input_image_tokens"].as_u64(),
      input_text_tokens: usage["input_text_tokens"].as_u64(),
      output_image_tokens: usage["output_image_tokens"].as_u64(),
      output_text_tokens: usage["output_text_tokens"].as_u64(),
      cached_tokens: usage["cache_read"].as_u64(),
      total_tokens: usage["total"].as_u64(),
      sent_bytes: unsigned(11),
      received_bytes: unsigned(12),
    })
  })?;
  Ok(rows.collect::<rusqlite::Result<_>>()?)
}
