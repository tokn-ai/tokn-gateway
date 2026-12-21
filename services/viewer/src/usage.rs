use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use tokn_core::util::now_unix_ms;

use super::database::open_readonly;
use super::schema::read_schema_version;
use crate::{Result, UsageSummary, UsageSummaryError};

mod images;
mod operations;
mod period;
pub use images::{trends_model_usage, ImageActivity};
pub use operations::{operation_breakdown, OperationBreakdown};
pub use period::{trends_period, OperationActivity, TrendDay, TrendModel};

/// Report recorded usage without creating or migrating the selected database.
pub fn usage_summary(
  path: &Path,
  window: std::time::Duration,
  account: Option<&str>,
  provider: Option<&str>,
) -> std::result::Result<Vec<UsageSummary>, UsageSummaryError> {
  if !path.try_exists().map_err(tokn_persistence::Error::from)? {
    return Ok(Vec::new());
  }
  tokn_persistence::UsageDb::open_readonly(path)?.summary_for_window(window, account, provider)
}

const ACTIVITY_DAYS: i64 = 365;
const TOKEN_DAYS: i64 = 30;
const MILLIS_PER_DAY: i64 = 24 * 60 * 60 * 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DailyActivity {
  pub day: String,
  pub requests: u64,
  pub input_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
  pub cached_tokens: Option<u64>,
  pub total_tokens: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub image_usage: Option<ImageActivity>,
}

/// Count recorded model requests for the last 365 UTC dates, including today.
/// Sum provider-reported tokens for the latest 30 dates only. Empty days in
/// that window have zero tokens. Unreported metrics and older dates use None.
/// A missing usage database returns an empty list. An existing database returns
/// dates in chronological order, including days with zero recorded requests.
pub fn daily_activity(usage_db: &Path) -> Result<Vec<DailyActivity>> {
  daily_activity_at(usage_db, now_unix_ms())
}

pub(super) fn daily_activity_at(usage_db: &Path, now_ts: i64) -> Result<Vec<DailyActivity>> {
  activity(usage_db, None, now_ts)
}

/// Trends can recover missing reports from the separately configured request store.
pub fn trends_activity(paths: &crate::DbPaths) -> Result<Vec<DailyActivity>> {
  activity(&paths.usage_db, Some(&paths.requests_dir), now_unix_ms())
}

fn activity(usage_db: &Path, requests_dir: Option<&Path>, now_ts: i64) -> Result<Vec<DailyActivity>> {
  let Some(mut conn) = open_readonly(usage_db)? else {
    return Ok(Vec::new());
  };
  let snapshot = conn.transaction()?;
  let schema_version = read_schema_version(&snapshot)?;
  let today = now_ts.div_euclid(MILLIS_PER_DAY) * MILLIS_PER_DAY;
  // Scan disjoint, indexed timestamp ranges in one read snapshot. Older
  // calendar buckets need only the index and never load request metadata.
  let range = "FROM requests WHERE ts >= ?1 AND ts < ?2";
  let mut counts = snapshot.prepare(&format!("SELECT COUNT(*) {range}"))?;
  let mut recent = snapshot.prepare(&format!("SELECT COUNT(*), {} {range}", token_sums(schema_version)))?;
  let mut days = Vec::with_capacity(ACTIVITY_DAYS as usize);
  for age in (0..ACTIVITY_DAYS).rev() {
    let start = today - age * MILLIS_PER_DAY;
    let include_tokens = age < TOKEN_DAYS;
    let query = if include_tokens { &mut recent } else { &mut counts };
    let day = query.query_row([start, start + MILLIS_PER_DAY], |row| {
      let requests = nonnegative(row.get(0)?);
      let tokens = |column: usize| {
        if !include_tokens {
          Ok(None)
        } else if requests == 0 {
          Ok(Some(0))
        } else {
          row.get::<_, Option<i64>>(column).map(optional_nonnegative)
        }
      };
      Ok(DailyActivity {
        day: tokn_persistence::requests::day_key(start / 1_000),
        requests,
        input_tokens: tokens(1)?,
        output_tokens: tokens(2)?,
        total_tokens: tokens(3)?,
        cached_tokens: tokens(4)?,
        image_usage: None,
      })
    })?;
    days.push(day);
  }
  drop((recent, counts));
  if schema_version >= USAGE_JSON_SCHEMA_VERSION {
    let reports = images::read(
      &snapshot,
      today - (TOKEN_DAYS - 1) * MILLIS_PER_DAY,
      today + MILLIS_PER_DAY,
    )?;
    // Release usage.db before opening any recorded responses.
    drop(snapshot);
    images::apply(&mut days, reports, requests_dir);
  }
  Ok(days)
}

const SESSION_ID_SCHEMA_VERSION: u32 = 2;
const USAGE_BREAKDOWN_SCHEMA_VERSION: u32 = 4;
const USAGE_JSON_SCHEMA_VERSION: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionUsage {
  pub session_id: String,
  pub request_count: u64,
  pub requests_with_usage: u64,
  pub input_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
  pub total_tokens: Option<u64>,
  pub cache_read_tokens: Option<u64>,
  pub cache_write_tokens: Option<u64>,
  pub reasoning_tokens: Option<u64>,
  pub requests: Vec<SessionRequestUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionRequestUsage {
  pub request_id: String,
  /// All provider-reported input tokens for this request.
  pub context_tokens: Option<u64>,
  /// Input tokens not covered by the provider-reported cache-read prefix.
  pub input_delta_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
}

/// Load aggregate and per-request provider-reported usage for one session.
///
/// A missing database or a session without usage rows returns `None`. The
/// viewer deliberately opens usage storage read-only and never migrates it.
pub fn get_session_usage(usage_db: &Path, session_id: &str) -> Result<Option<SessionUsage>> {
  let Some(conn) = open_readonly(usage_db)? else {
    return Ok(None);
  };
  let schema_version = read_schema_version(&conn)?;
  if schema_version < SESSION_ID_SCHEMA_VERSION {
    return Err(crate::Error::UnsupportedUsageSchema {
      version: schema_version,
    });
  }

  let totals = select_session_usage(&conn, session_id, schema_version)?;
  let Some(totals) = totals else {
    return Ok(None);
  };
  let requests = if schema_version >= USAGE_JSON_SCHEMA_VERSION {
    select_json_request_usage(&conn, session_id)?
  } else {
    select_legacy_request_usage(&conn, session_id, schema_version)?
  };
  Ok(Some(SessionUsage {
    session_id: session_id.to_string(),
    request_count: totals.request_count,
    requests_with_usage: totals.requests_with_usage,
    input_tokens: totals.input_tokens,
    output_tokens: totals.output_tokens,
    total_tokens: totals.total_tokens,
    cache_read_tokens: totals.cache_read_tokens,
    cache_write_tokens: totals.cache_write_tokens,
    reasoning_tokens: totals.reasoning_tokens,
    requests,
  }))
}

#[derive(Debug)]
struct UsageTotals {
  request_count: u64,
  requests_with_usage: u64,
  input_tokens: Option<u64>,
  output_tokens: Option<u64>,
  total_tokens: Option<u64>,
  cache_read_tokens: Option<u64>,
  cache_write_tokens: Option<u64>,
  reasoning_tokens: Option<u64>,
}

fn select_session_usage(conn: &Connection, session_id: &str, schema_version: u32) -> Result<Option<UsageTotals>> {
  let (reported, cache_write, reasoning) = if schema_version >= USAGE_JSON_SCHEMA_VERSION {
    (
      "usage_json IS NOT NULL AND json_valid(usage_json)".to_owned(),
      json_token_sum("$.cache_write"),
      json_token_sum("$.reasoning"),
    )
  } else {
    let (input, output, _, reasoning) = legacy_columns(schema_version);
    (
      format!("{input} IS NOT NULL OR {output} IS NOT NULL"),
      "NULL".to_owned(),
      format!("SUM(MAX({reasoning}, 0))"),
    )
  };
  let sql = format!(
    "SELECT
       COUNT(*),
       SUM(CASE WHEN {reported} THEN 1 ELSE 0 END),
       {tokens},
       {cache_write},
       {reasoning}
     FROM requests
     WHERE session_id = ?1
     HAVING COUNT(*) > 0",
    tokens = token_sums(schema_version),
  );
  select_usage_totals(conn, &sql, session_id)
}

fn select_json_request_usage(conn: &Connection, session_id: &str) -> Result<Vec<SessionRequestUsage>> {
  let mut stmt = conn.prepare(
    "SELECT
       request_id,
       CASE
         WHEN json_valid(usage_json) AND json_type(usage_json, '$.input') IN ('integer', 'real')
         THEN MAX(CAST(json_extract(usage_json, '$.input') AS INTEGER), 0)
       END,
       CASE
         WHEN json_valid(usage_json) AND json_type(usage_json, '$.input') IN ('integer', 'real')
         THEN MAX(
           CAST(json_extract(usage_json, '$.input') AS INTEGER)
             - CASE
               WHEN json_type(usage_json, '$.cache_read') IN ('integer', 'real')
               THEN MAX(CAST(json_extract(usage_json, '$.cache_read') AS INTEGER), 0)
               ELSE 0
             END,
           0
         )
       END,
       CASE
         WHEN json_valid(usage_json) AND json_type(usage_json, '$.output') IN ('integer', 'real')
         THEN MAX(CAST(json_extract(usage_json, '$.output') AS INTEGER), 0)
       END
     FROM requests
     WHERE session_id = ?1 AND request_id IS NOT NULL AND request_id != ''",
  )?;
  let rows = stmt.query_map(params![session_id], request_usage_from_row)?;
  rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

// Keep per-request operation totals and aggregate model totals in sync.
fn total_tokens(schema_version: u32) -> String {
  if schema_version == 0 {
    return "NULL".to_owned();
  }
  if schema_version < USAGE_JSON_SCHEMA_VERSION {
    let (input, output, _, _) = legacy_columns(schema_version);
    return format!(
      "CASE WHEN {input} IS NOT NULL OR {output} IS NOT NULL
       THEN MAX(COALESCE({input}, 0), 0) + MAX(COALESCE({output}, 0), 0) END"
    );
  }
  "CASE
     WHEN json_valid(usage_json) AND json_type(usage_json, '$.total') IN ('integer', 'real')
     THEN MAX(CAST(json_extract(usage_json, '$.total') AS INTEGER), 0)
     WHEN json_valid(usage_json)
       AND (
         json_type(usage_json, '$.input') IN ('integer', 'real')
         OR json_type(usage_json, '$.output') IN ('integer', 'real')
       )
     THEN
       CASE WHEN json_type(usage_json, '$.input') IN ('integer', 'real')
         THEN MAX(CAST(json_extract(usage_json, '$.input') AS INTEGER), 0)
         ELSE 0
       END
       + CASE WHEN json_type(usage_json, '$.output') IN ('integer', 'real')
         THEN MAX(CAST(json_extract(usage_json, '$.output') AS INTEGER), 0)
         ELSE 0
       END
   END"
    .to_string()
}

fn json_token_sum(path: &str) -> String {
  format!(
    "SUM(CASE
       WHEN json_valid(usage_json) AND json_type(usage_json, '{path}') IN ('integer', 'real')
       THEN MAX(CAST(json_extract(usage_json, '{path}') AS INTEGER), 0)
     END)"
  )
}

fn legacy_columns(schema_version: u32) -> (&'static str, &'static str, &'static str, &'static str) {
  if schema_version >= USAGE_BREAKDOWN_SCHEMA_VERSION {
    ("input_tok", "output_tok", "cached_tok", "reasoning_tok")
  } else {
    ("prompt_tok", "completion_tok", "NULL", "NULL")
  }
}

// Both daily and session totals use input, output, total and cache read in
// that order. Cached tokens are already included in the input count.
fn token_sums(schema_version: u32) -> String {
  if schema_version >= USAGE_JSON_SCHEMA_VERSION {
    return [
      json_token_sum("$.input"),
      json_token_sum("$.output"),
      format!("SUM({})", total_tokens(schema_version)),
      json_token_sum("$.cache_read"),
    ]
    .join(", ");
  }
  if schema_version == 0 {
    return "NULL, NULL, NULL, NULL".to_owned();
  }
  let (input_column, output_column, cache_read_column, _) = legacy_columns(schema_version);
  format!(
    "SUM(MAX({input_column}, 0)),
       SUM(MAX({output_column}, 0)),
       SUM({}),
       SUM(MAX({cache_read_column}, 0))",
    total_tokens(schema_version)
  )
}

fn select_legacy_request_usage(
  conn: &Connection,
  session_id: &str,
  schema_version: u32,
) -> Result<Vec<SessionRequestUsage>> {
  let (input_column, output_column, cache_read_column, _) = legacy_columns(schema_version);
  let sql = format!(
    "SELECT
       request_id,
       MAX({input_column}, 0),
       CASE
         WHEN {input_column} IS NOT NULL
         THEN MAX({input_column} - COALESCE(MAX({cache_read_column}, 0), 0), 0)
       END,
       MAX({output_column}, 0)
     FROM requests
     WHERE session_id = ?1 AND request_id IS NOT NULL AND request_id != ''"
  );
  let mut stmt = conn.prepare(&sql)?;
  let rows = stmt.query_map(params![session_id], request_usage_from_row)?;
  rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

fn request_usage_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRequestUsage> {
  Ok(SessionRequestUsage {
    request_id: row.get(0)?,
    context_tokens: optional_nonnegative(row.get(1)?),
    input_delta_tokens: optional_nonnegative(row.get(2)?),
    output_tokens: optional_nonnegative(row.get(3)?),
  })
}

fn select_usage_totals(conn: &Connection, sql: &str, session_id: &str) -> Result<Option<UsageTotals>> {
  conn
    .query_row(sql, params![session_id], |row| {
      Ok(UsageTotals {
        request_count: nonnegative(row.get(0)?),
        requests_with_usage: nonnegative(row.get(1)?),
        input_tokens: optional_nonnegative(row.get(2)?),
        output_tokens: optional_nonnegative(row.get(3)?),
        total_tokens: optional_nonnegative(row.get(4)?),
        cache_read_tokens: optional_nonnegative(row.get(5)?),
        cache_write_tokens: optional_nonnegative(row.get(6)?),
        reasoning_tokens: optional_nonnegative(row.get(7)?),
      })
    })
    .optional()
    .map_err(Into::into)
}

fn nonnegative(value: i64) -> u64 {
  value.max(0) as u64
}

fn optional_nonnegative(value: Option<i64>) -> Option<u64> {
  value.map(nonnegative)
}

fn add(total: &mut Option<u64>, value: Option<u64>) {
  if let Some(n) = value {
    *total = Some(total.unwrap_or_default().saturating_add(n));
  }
}
