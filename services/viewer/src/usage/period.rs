use std::{collections::BTreeMap, io};

use rusqlite::{params, Connection};
use serde::Serialize;
use time::{macros::format_description, Date, Duration};
use tokn_core::endpoint::{APPROVAL_MODEL, WEB_PATH};

use super::{
  add, images, nonnegative, open_readonly, optional_nonnegative, read_schema_version, token_sums, total_tokens,
  DailyActivity, ACTIVITY_DAYS, MILLIS_PER_DAY, USAGE_JSON_SCHEMA_VERSION,
};
use crate::{DbPaths, RequestOperation, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrendDay {
  #[serde(flatten)]
  pub activity: DailyActivity,
  pub models: Vec<TrendModel>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub approval: Option<OperationActivity>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub web: Option<OperationActivity>,
}

/// A subset of the day's requests, already counted in daily and model totals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OperationActivity {
  pub requests: u64,
  /// Transport or HTTP failures, independent of any review decision.
  pub failed: u64,
  /// Retain individual measurements for exact percentiles across UTC days.
  pub latency_ms: Vec<u64>,
  pub total_tokens: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TrendModel {
  pub model: String,
  pub providers: Vec<String>,
  pub requests: u64,
  pub input_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
  pub cached_tokens: Option<u64>,
  pub total_tokens: Option<u64>,
}

/// Read 1–365 consecutive UTC dates, oldest first, ending on `end_day`
/// (YYYY-MM-DD) inclusive. Missing usage storage produces an empty list.
/// Every date in an existing store has a bucket, including days with no traffic.
pub fn trends_period(paths: &DbPaths, end_day: &str, days: u16) -> Result<Vec<TrendDay>> {
  let days = i64::from(days);
  if !(1..=ACTIVITY_DAYS).contains(&days) {
    return Err(io::Error::new(io::ErrorKind::InvalidInput, "Expected 1 to 365 days").into());
  }
  let invalid_day = || io::Error::new(io::ErrorKind::InvalidInput, "Invalid UTC day");
  if end_day.len() != 10 {
    return Err(invalid_day().into());
  }
  let end = Date::parse(end_day, format_description!("[year]-[month]-[day]")).map_err(|_| invalid_day())?;
  let first = end - Duration::days(days - 1);
  if first.year() < 0 {
    return Err(invalid_day().into());
  }
  let Some(mut conn) = open_readonly(&paths.usage_db)? else {
    return Ok(Vec::new());
  };
  let version = read_schema_version(&conn)?;
  let (models_sql, operations_sql) = period_queries(&conn, version)?;
  let mut period = Vec::with_capacity(days as usize);
  for offset in 0..days {
    let date = first + Duration::days(offset);
    let start = date.midnight().assume_utc().unix_timestamp() * 1_000;
    let stop = start + MILLIS_PER_DAY;
    // Model totals, operation subsets and image candidates must see the same requests.
    // Hold the read lock for one indexed day, never across response recovery.
    let snapshot = conn.transaction()?;
    let models = read_models(&snapshot, &models_sql, start, stop)?;
    let mut day = summarize(date, models);
    if let Some(sql) = operations_sql.as_deref().filter(|_| day.activity.requests > 0) {
      read_operations(&snapshot, sql, start, stop, &mut day)?;
    }
    if version >= USAGE_JSON_SCHEMA_VERSION && day.activity.requests > 0 {
      let reports = images::read(&snapshot, start, stop)?;
      drop(snapshot);
      images::apply_day(&mut day, reports, &paths.requests_dir);
    }
    period.push(day);
  }
  Ok(period)
}

fn period_queries(conn: &Connection, version: u32) -> Result<(String, Option<String>)> {
  let table = conn.prepare("SELECT * FROM requests LIMIT 0")?;
  let columns = table.column_names();
  let model = if columns.contains(&"model") {
    "model"
  } else {
    "'unknown'"
  };
  let provider = if columns.contains(&"provider_id") {
    "provider_id"
  } else {
    "NULL"
  };
  let models = format!(
    "SELECT {model}, {provider}, COUNT(*), {}
     FROM requests WHERE ts >= ?1 AND ts < ?2
     GROUP BY 1, 2 ORDER BY 1, 2",
    token_sums(version)
  );
  // Older stores may have model totals but no recorded operation.
  if !columns.contains(&"endpoint") {
    return Ok((models, None));
  }
  let latency = if columns.contains(&"ctx_json") {
    "CASE WHEN json_valid(ctx_json) THEN json_extract(ctx_json, '$.latency_ms') END"
  } else if columns.contains(&"latency_ms") {
    "latency_ms"
  } else {
    "NULL"
  };
  let status = if columns.contains(&"status") { "status" } else { "NULL" };
  let error = if columns.contains(&"request_error") {
    "request_error IS NOT NULL"
  } else {
    "0"
  };
  let operations = format!(
    "SELECT endpoint, {model}, {status}, {error}, {latency}, {}
     FROM requests WHERE ts >= ?1 AND ts < ?2
       AND ({model} = ?3 OR endpoint = 'web' OR instr(endpoint, ?4) > 0)",
    total_tokens(version)
  );
  Ok((models, Some(operations)))
}

fn read_operations(conn: &Connection, sql: &str, start: i64, stop: i64, day: &mut TrendDay) -> Result<()> {
  let mut stmt = conn.prepare_cached(sql)?;
  let mut rows = stmt.query(params![start, stop, APPROVAL_MODEL, WEB_PATH])?;
  while let Some(row) = rows.next()? {
    // SQL only narrows the candidates. Validate the actual inbound endpoint,
    // counting a batch of web commands as one request.
    let endpoint = row.get_ref(0)?.as_str().ok();
    let model = row.get_ref(1)?.as_str().ok();
    let activity = match RequestOperation::from_metadata(endpoint, model, None) {
      Some(RequestOperation::Web) => day.web.get_or_insert_default(),
      Some(RequestOperation::Approval) => day.approval.get_or_insert_default(),
      _ => continue,
    };
    activity.requests += 1;
    if row.get::<_, bool>(3)? || row.get::<_, Option<i64>>(2)?.is_some_and(|s| !(200..300).contains(&s)) {
      activity.failed += 1;
    }
    if let Some(ms) = row.get_ref(4)?.as_i64().ok().and_then(|ms| u64::try_from(ms).ok()) {
      activity.latency_ms.push(ms);
    }
    add(&mut activity.total_tokens, optional_nonnegative(row.get(5)?));
  }
  Ok(())
}

fn read_models(conn: &Connection, sql: &str, start: i64, stop: i64) -> Result<Vec<TrendModel>> {
  let mut stmt = conn.prepare_cached(sql)?;
  let mut rows = stmt.query([start, stop])?;
  let mut models = BTreeMap::<String, TrendModel>::new();
  while let Some(row) = rows.next()? {
    let model = models.entry(row.get(0)?).or_insert_with_key(|name| TrendModel {
      model: name.clone(),
      ..Default::default()
    });
    if let Some(provider) = row.get::<_, Option<String>>(1)?.filter(|p| !p.is_empty()) {
      model.providers.push(provider);
    }
    model.requests += nonnegative(row.get(2)?);
    add(&mut model.input_tokens, optional_nonnegative(row.get(3)?));
    add(&mut model.output_tokens, optional_nonnegative(row.get(4)?));
    add(&mut model.total_tokens, optional_nonnegative(row.get(5)?));
    add(&mut model.cached_tokens, optional_nonnegative(row.get(6)?));
  }
  Ok(models.into_values().collect())
}

fn summarize(date: Date, models: Vec<TrendModel>) -> TrendDay {
  // An empty day has zero usage. On busy days, preserve the distinction
  // between a reported zero and a metric that no provider reported.
  let sum = |metric: fn(&TrendModel) -> Option<u64>| {
    if models.is_empty() {
      Some(0)
    } else {
      models.iter().filter_map(metric).reduce(u64::saturating_add)
    }
  };
  let activity = DailyActivity {
    day: date.to_string(),
    requests: models.iter().map(|m| m.requests).sum(),
    input_tokens: sum(|m| m.input_tokens),
    output_tokens: sum(|m| m.output_tokens),
    cached_tokens: sum(|m| m.cached_tokens),
    total_tokens: sum(|m| m.total_tokens),
    image_usage: None,
  };
  TrendDay {
    activity,
    models,
    approval: None,
    web: None,
  }
}
