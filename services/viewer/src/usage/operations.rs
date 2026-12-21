use rusqlite::{params, Connection, Row};
use serde::Serialize;
use tokn_core::endpoint::{APPROVAL_MODEL, WEB_PATH};

use super::{add, open_readonly, optional_nonnegative, period::parse_day, total_tokens, TrendDay, MILLIS_PER_DAY};
use crate::{
  days::DayFile,
  requests::{saved_operation, SavedOperation},
  schema::RequestSchema,
  DbPaths, RequestOperation, Result,
};

/// Decisions count successful reviews. Web actions count individual commands
/// even when their enclosing request failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OperationBreakdown {
  pub accepted: u64,
  pub rejected: u64,
  pub queries: u64,
  pub fetches: u64,
  /// Number of Web requests with at least one recognized command.
  pub web_classified: u64,
}

fn has_ids(columns: &[&str]) -> bool {
  columns.contains(&"id") && columns.contains(&"request_id")
}

fn operation_sql(columns: &[&str], fields: &str) -> Option<String> {
  if !columns.contains(&"endpoint") {
    return None;
  }
  let model = if columns.contains(&"model") { "model" } else { "NULL" };
  let status = if columns.contains(&"status") { "status" } else { "NULL" };
  let error = if columns.contains(&"request_error") {
    "request_error IS NOT NULL"
  } else {
    "0"
  };
  Some(format!(
    "SELECT endpoint, {model}, {status}, {error}, {fields}
     FROM requests WHERE ts >= ?1 AND ts < ?2
       AND ({model} = ?3 OR endpoint = 'web' OR instr(endpoint, ?4) > 0)"
  ))
}

pub(super) fn summary_sql(columns: &[&str], version: u32) -> Option<String> {
  let latency = if columns.contains(&"ctx_json") {
    "CASE WHEN json_valid(ctx_json) THEN json_extract(ctx_json, '$.latency_ms') END"
  } else if columns.contains(&"latency_ms") {
    "latency_ms"
  } else {
    "NULL"
  };
  let id = if has_ids(columns) {
    "CASE WHEN request_id <> '' THEN id END"
  } else {
    "NULL"
  };
  operation_sql(columns, &format!("{latency}, {}, {id}", total_tokens(version)))
}

// SQL only narrows the candidates. Verify the inbound endpoint in both
// passes so a coincidental URL match cannot contribute to either count.
fn classify(row: &Row<'_>) -> rusqlite::Result<Option<(RequestOperation, bool)>> {
  let endpoint = row.get_ref(0)?.as_str().ok();
  let model = row.get_ref(1)?.as_str().ok();
  let Some(operation @ (RequestOperation::Approval | RequestOperation::Web)) =
    RequestOperation::from_metadata(endpoint, model, None)
  else {
    return Ok(None);
  };
  let failed = row.get::<_, bool>(3)? || row.get::<_, Option<i64>>(2)?.is_some_and(|s| !(200..300).contains(&s));
  Ok(Some((operation, failed)))
}

pub(super) fn read_summary(conn: &Connection, sql: &str, start: i64, stop: i64, day: &mut TrendDay) -> Result<()> {
  let mut stmt = conn.prepare_cached(sql)?;
  let mut rows = stmt.query(params![start, stop, APPROVAL_MODEL, WEB_PATH])?;
  let mut last_id = 0;
  while let Some(row) = rows.next()? {
    let Some((operation, failed)) = classify(row)? else {
      continue;
    };
    let web = operation == RequestOperation::Web;
    let activity = if web { &mut day.web } else { &mut day.approval }.get_or_insert_default();
    activity.requests += 1;
    activity.failed += u64::from(failed);
    if let Some(ms) = row.get_ref(4)?.as_i64().ok().and_then(|ms| u64::try_from(ms).ok()) {
      activity.latency_ms.push(ms);
    }
    add(&mut activity.total_tokens, optional_nonnegative(row.get(5)?));
    if web || !failed {
      last_id = last_id.max(row.get::<_, Option<i64>>(6)?.unwrap_or_default());
    }
  }
  day.operation_cursor = (last_id > 0).then(|| last_id.to_string());
  Ok(())
}

fn capture_ids(paths: &DbPaths, start: i64, cursor: i64) -> Result<Vec<(String, RequestOperation)>> {
  let Some(conn) = open_readonly(&paths.usage_db)? else {
    return Ok(vec![]);
  };
  let table = conn.prepare("SELECT * FROM requests LIMIT 0")?;
  let columns = table.column_names();
  let Some(mut sql) = operation_sql(&columns, "request_id").filter(|_| has_ids(&columns)) else {
    return Ok(vec![]);
  };
  // Adjacent requests often share body data, especially in indexed archives.
  sql.push_str(" AND id <= ?5 AND request_id <> '' ORDER BY ts, id");
  let mut stmt = conn.prepare(&sql)?;
  let mut rows = stmt.query(params![start, start + MILLIS_PER_DAY, APPROVAL_MODEL, WEB_PATH, cursor])?;
  let mut ids = Vec::new();
  while let Some(row) = rows.next()? {
    if let Some((operation, failed)) = classify(row)? {
      if operation == RequestOperation::Web || !failed {
        ids.push((row.get(4)?, operation));
      }
    }
  }
  Ok(ids)
}

/// Read a single report day's saved decisions and commands after the fast
/// usage query. The cursor comes from the same day's TrendDay.
pub fn operation_breakdown(paths: &DbPaths, day: &str, cursor: &str) -> Result<OperationBreakdown> {
  let start = parse_day(day)?.midnight().assume_utc().unix_timestamp() * 1_000;
  let cursor = cursor
    .parse::<i64>()
    .ok()
    .filter(|n| *n > 0 && n.to_string() == cursor)
    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid operation cursor"))?;
  let ids = capture_ids(paths, start, cursor)?;
  let mut counts = OperationBreakdown::default();
  if ids.is_empty() {
    return Ok(counts);
  }
  let file = DayFile {
    day: day.to_owned(),
    path: paths.requests_dir.join(format!("{day}.db")),
  };
  let Some(mut conn) = file.open()? else {
    return Ok(counts);
  };
  if !RequestSchema::read(&conn)?.has_request_id() {
    return Ok(counts);
  }
  conn.prepare_body_scan()?;
  for (id, operation) in ids {
    match saved_operation(&conn, &id, operation)? {
      Some(SavedOperation::Accepted) => counts.accepted += 1,
      Some(SavedOperation::Rejected) => counts.rejected += 1,
      Some(SavedOperation::Web { queries, fetches }) => {
        counts.web_classified += 1;
        counts.queries += queries;
        counts.fetches += fetches;
      }
      None => {}
    }
  }
  Ok(counts)
}
