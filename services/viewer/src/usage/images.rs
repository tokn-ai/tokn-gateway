//! Image requests are a subset of daily activity. Only missing fields from a
//! matching saved response may increase the totals already computed by SQL.
use super::{add, open_readonly, DailyActivity, Result, TrendDay, TrendModel, UsageSummary};
use crate::{days::DayFile, requests::saved_image_usage, DbPaths, ImageUsage};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, time::Duration};
use tokn_core::{endpoint::llm_operation, request_classification::has_image_input_usage, util::now_unix_ms};
use tokn_persistence::requests::day_key;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct ImageActivity {
  pub edits: u64,
  pub generations: u64,
  pub variations: u64,
  pub understanding: u64,
  pub breakdown_reports: u64,
  pub recovered: u64,
  pub total_tokens: Option<u64>,
  pub input_image_tokens: Option<u64>,
  pub input_text_tokens: Option<u64>,
  pub output_image_tokens: Option<u64>,
  pub output_text_tokens: Option<u64>,
}

pub(super) struct Report {
  id: Option<String>,
  operation: &'static str,
  model: String,
  provider: Option<String>,
  account: Option<String>,
  initiator: Option<String>,
  usage: ImageUsage,
}

type Reports = BTreeMap<String, Vec<Report>>;

fn has_breakdown(usage: &ImageUsage) -> bool {
  usage.input_image_tokens.is_some()
    || usage.input_text_tokens.is_some()
    || usage.output_image_tokens.is_some()
    || usage.output_text_tokens.is_some()
}

pub(super) fn read(conn: &Connection, start: i64, end: i64) -> Result<Reports> {
  // Narrow the scan in SQLite. Validate path hints and structured fields
  // below, without relying on a particular model name or a tool declaration.
  let mut stmt = conn.prepare_cached(
    "SELECT ts, request_id, endpoint, params_json, usage_json, model, account_id, provider_id, status
     FROM requests WHERE ts >= ?1 AND ts < ?2
       AND (endpoint LIKE '%images%' OR params_json LIKE '%image_understanding%'
            OR usage_json LIKE '%image_tokens%' OR usage_json LIKE '%images_%')",
  )?;
  let mut rows = stmt.query([start, end])?;
  let mut reports = Reports::new();
  while let Some(row) = rows.next()? {
    let text = |i: usize| row.get_ref(i).ok()?.as_str().ok();
    let json = |i| {
      text(i)
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_default()
    };
    let params = json(3);
    let normalized = json(4);
    let routed = [text(5), text(7)].into_iter().flatten().any(|s| !s.trim().is_empty());
    let purpose = &params["request_classification"]["purpose"];
    let label = llm_operation(text(2), normalized["kind"].as_str(), routed, None, None);
    let (operation, direct) = match label {
      Some(name @ ("images_edits" | "images_generations" | "images_variations")) => (name, true),
      Some("responses" | "chat_completions" | "messages")
        if normalized["output_image_tokens"].as_u64().is_some_and(|n| n > 0) && purpose != "compaction" =>
      {
        ("images_generations", false)
      }
      _ if purpose == "image_understanding"
        || (purpose.is_null() && has_image_input_usage(label, normalized["input_image_tokens"].as_u64())) =>
      {
        ("image_understanding", false)
      }
      _ => continue,
    };
    // Never discard a valid aggregate and add it again if another field is malformed.
    let Ok(usage) = serde_json::from_value::<Option<ImageUsage>>(normalized) else {
      continue;
    };
    let usage = usage.unwrap_or_default();
    let recover = direct
      && [
        usage.input_tokens,
        usage.output_tokens,
        usage.input_image_tokens,
        usage.input_text_tokens,
        usage.output_image_tokens,
        usage.output_text_tokens,
      ]
      .contains(&None)
      && row
        .get::<_, Option<i64>>(8)?
        .is_some_and(|status| (200..300).contains(&status));
    let day = day_key(row.get::<_, i64>(0)?.div_euclid(1_000));
    reports.entry(day).or_default().push(Report {
      id: text(1).filter(|id| recover && !id.is_empty()).map(str::to_owned),
      operation,
      model: row.get(5)?,
      account: row.get(6)?,
      provider: row.get(7)?,
      initiator: params["initiator"].as_str().map(str::to_owned),
      usage,
    });
  }
  Ok(reports)
}

struct Recovered {
  input: Option<u64>,
  output: Option<u64>,
  total: Option<u64>,
}

fn reconcile(stored: &mut ImageUsage, saved: ImageUsage) -> Option<Recovered> {
  let input = saved.input_tokens.filter(|_| stored.input_tokens.is_none());
  let output = saved.output_tokens.filter(|_| stored.output_tokens.is_none());
  // Daily SQL falls back to input + output if there is no explicit total.
  // Preserve that contribution, including a provider-reported zero.
  let total = if stored.total_tokens.is_some() {
    None
  } else if let Some(total) = saved.total_tokens {
    let counted = stored
      .input_tokens
      .unwrap_or_default()
      .saturating_add(stored.output_tokens.unwrap_or_default());
    (total > counted || (stored.input_tokens.is_none() && stored.output_tokens.is_none()))
      .then(|| total.saturating_sub(counted))
  } else {
    let mut sum = input;
    add(&mut sum, output);
    sum
  };
  let before = stored.clone();
  stored.input_image_tokens = stored.input_image_tokens.or(saved.input_image_tokens);
  stored.input_text_tokens = stored.input_text_tokens.or(saved.input_text_tokens);
  stored.output_image_tokens = stored.output_image_tokens.or(saved.output_image_tokens);
  stored.output_text_tokens = stored.output_text_tokens.or(saved.output_text_tokens);
  (input.is_some() || output.is_some() || total.is_some() || *stored != before).then_some(Recovered {
    input,
    output,
    total,
  })
}

fn visit(reports: Reports, dir: Option<&Path>, mut record: impl FnMut(&str, Report, Option<Recovered>)) {
  for (day, rows) in reports {
    let file = dir.map(|dir| DayFile {
      day: day.clone(),
      path: dir.join(format!("{day}.db")),
    });
    let mut archive = None;
    for mut row in rows {
      let saved = file
        .as_ref()
        .zip(row.id.as_deref())
        .and_then(|(file, id)| saved_image_usage(file, &mut archive, id, row.operation));
      let recovered = saved.and_then(|saved| reconcile(&mut row.usage, saved));
      record(&day, row, recovered);
    }
  }
}

pub(super) fn apply(days: &mut [DailyActivity], reports: Reports, dir: Option<&Path>) {
  visit(reports, dir, |day, row, recovered| {
    let Ok(i) = days.binary_search_by(|entry| entry.day.as_str().cmp(day)) else {
      return;
    };
    record(&mut days[i], &mut [], row, recovered);
  });
}

pub(super) fn apply_day(day: &mut TrendDay, reports: Reports, dir: &Path) {
  visit(reports, Some(dir), |_, row, recovered| {
    record(&mut day.activity, &mut day.models, row, recovered);
  });
}

fn record(daily: &mut DailyActivity, models: &mut [TrendModel], row: Report, recovered: Option<Recovered>) {
  let images = daily.image_usage.get_or_insert_default();
  match row.operation {
    "images_edits" => images.edits += 1,
    "images_generations" => images.generations += 1,
    "images_variations" => images.variations += 1,
    _ => images.understanding += 1,
  }
  if let Some(total) = row.usage.total_tokens {
    add(&mut images.total_tokens, Some(total));
  } else {
    add(&mut images.total_tokens, row.usage.input_tokens);
    add(&mut images.total_tokens, row.usage.output_tokens);
  }
  if let Some(extra) = recovered {
    images.recovered += 1;
    add(&mut images.total_tokens, extra.total);
    add(&mut daily.input_tokens, extra.input);
    add(&mut daily.output_tokens, extra.output);
    add(&mut daily.total_tokens, extra.total);
    if let Ok(i) = models.binary_search_by(|m| m.model.cmp(&row.model)) {
      let model = &mut models[i];
      add(&mut model.input_tokens, extra.input);
      add(&mut model.output_tokens, extra.output);
      add(&mut model.total_tokens, extra.total);
    }
  }
  if has_breakdown(&row.usage) {
    images.breakdown_reports += 1;
    add(&mut images.input_image_tokens, row.usage.input_image_tokens);
    add(&mut images.input_text_tokens, row.usage.input_text_tokens);
    add(&mut images.output_image_tokens, row.usage.output_image_tokens);
    add(&mut images.output_text_tokens, row.usage.output_text_tokens);
  }
}

/// Keep the rolling model table consistent with the daily totals. Both
/// queries use the same cutoff and provider/account/model/initiator grouping.
pub fn trends_model_usage(paths: &DbPaths, window: Duration) -> Result<Vec<UsageSummary>> {
  let Some(mut conn) = open_readonly(&paths.usage_db)? else {
    return Ok(Vec::new());
  };
  let start = now_unix_ms().saturating_sub(i64::try_from(window.as_millis()).unwrap_or(i64::MAX));
  let snapshot = conn.transaction()?;
  let mut models = tokn_persistence::UsageDb::summary_in(&snapshot, start, None, None)?;
  let mut reports = read(&snapshot, start, i64::MAX)?;
  drop(snapshot);
  // The rolling model table has no breakdown. Skip breakdown-only repairs.
  for rows in reports.values_mut() {
    rows.retain(|row| row.id.is_some() && (row.usage.input_tokens.is_none() || row.usage.output_tokens.is_none()));
  }
  visit(reports, Some(&paths.requests_dir), |_, row, recovered| {
    let Some(extra) = recovered else { return };
    if let Some(model) = models.iter_mut().find(|model| {
      model.model == row.model
        && model.account == row.account
        && model.provider == row.provider
        && model.initiator == row.initiator
    }) {
      model.input_tokens = model.input_tokens.saturating_add(extra.input.unwrap_or(0));
      model.output_tokens = model.output_tokens.saturating_add(extra.output.unwrap_or(0));
    }
  });
  Ok(models)
}
