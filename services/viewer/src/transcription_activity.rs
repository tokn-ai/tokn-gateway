//! Codex transcription is a model-less proxy call. Read the request store
//! independently of usage.db, one selected UTC day at a time.
use std::path::Path;

use serde::Serialize;
use tokn_core::endpoint::{is_transcription, TRANSCRIPTION_PATH};

use crate::{
  database::DayConnection, days::DayFile, is_valid_request_day, requests::transcription_text, schema::RequestSchema,
  Result,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TranscriptionActivity {
  pub with_text: u64,
  pub empty: u64,
  pub unavailable: u64,
  pub failed: u64,
  /// Individual completed attempts let the selected period compute exact
  /// percentiles across days with very different request volumes.
  pub latency_ms: Vec<u64>,
}

/// Return counts and timings only. Audio, transcripts, asset references and
/// request identifiers never leave the viewer through this query.
pub fn transcription_activity(requests_dir: &Path, day: &str) -> Result<TranscriptionActivity> {
  if !is_valid_request_day(day) {
    return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid request day").into());
  }
  let file = DayFile {
    day: day.to_string(),
    path: requests_dir.join(format!("{day}.db")),
  };
  let mut activity = TranscriptionActivity::default();
  let Some(conn) = file.open()? else {
    return Ok(activity);
  };
  let captures = completed_requests(&conn, &mut activity)?;
  // A live snapshot holds a SQLite read transaction. Release it between
  // batches so a busy day cannot block new writes for the entire scan.
  let archive = (!conn.is_live()).then_some(conn);
  for batch in captures.chunks(16) {
    let live = if archive.is_none() { file.open()? } else { None };
    let Some(conn) = archive.as_ref().or(live.as_ref()) else {
      activity.unavailable += batch.len() as u64;
      continue;
    };
    for (id, row) in batch {
      match transcription_text(conn, id, Some(*row)) {
        Ok(Some(text)) if text.trim().is_empty() => activity.empty += 1,
        Ok(Some(_)) => activity.with_text += 1,
        Ok(None) | Err(_) => activity.unavailable += 1,
      }
    }
  }
  Ok(activity)
}

fn completed_requests(conn: &DayConnection, activity: &mut TranscriptionActivity) -> Result<Vec<(String, i64)>> {
  let schema = RequestSchema::read(conn)?;
  // Do not scan the requests view: that would join both wire directions
  // (and their large multipart bodies) for every unrelated request.
  let (table, id, row_id) = if schema.is_split() {
    ("request_connection", "request_id", "rowid")
  } else {
    ("requests", schema.legacy_request_id_sql(), "id")
  };
  let error = if schema.has_request_id() {
    "request_error IS NOT NULL"
  } else {
    "0"
  };
  let latency = if schema.has_params_json() {
    "CASE WHEN json_valid(ctx_json) THEN json_extract(ctx_json, '$.latency_ms') END"
  } else {
    "latency_ms"
  };
  // Some older proxies only recorded a URL. Look it up by primary key
  // only when the endpoint is absent, without reading the uploaded audio.
  let inbound = if schema.is_split() {
    "(SELECT inbound_req_url FROM request_downstream WHERE request_id = r.request_id)"
  } else {
    "inbound_req_url"
  };
  let mut stmt = conn.prepare(&format!(
    "SELECT CASE WHEN endpoint IS NULL OR endpoint IN ('', 'unknown') THEN {inbound} ELSE endpoint END,
            {id}, {row_id}, status, {error}, {latency}
     FROM {table} r WHERE instr(endpoint, ?1) > 0 OR endpoint IS NULL OR endpoint IN ('', 'unknown', 'transcription')"
  ))?;
  let mut rows = stmt.query([TRANSCRIPTION_PATH])?;
  let mut captures = Vec::new();
  while let Some(row) = rows.next()? {
    if !is_transcription(row.get_ref(0)?.as_str().unwrap_or_default()) {
      continue;
    }
    // The HTTP status can be available while a response is still being
    // received. The gateway writes latency_ms at completion.
    let Some(latency) = row.get_ref(5)?.as_i64().ok().and_then(|ms| u64::try_from(ms).ok()) else {
      continue;
    };
    activity.latency_ms.push(latency);
    let status = row.get::<_, Option<i64>>(3)?;
    if row.get::<_, bool>(4)? || status.is_some_and(|s| !(200..300).contains(&s)) {
      activity.failed += 1;
    } else if status.is_none() {
      activity.unavailable += 1;
    } else {
      captures.push((row.get(1)?, row.get(2)?));
    }
  }
  Ok(captures)
}
