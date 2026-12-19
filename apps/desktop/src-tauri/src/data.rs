use anyhow::Result;
use serde::Serialize;
use std::time::Duration;

#[derive(Serialize)]
pub struct UsageSummary {
  pub account: Option<String>,
  pub provider: Option<String>,
  pub model: String,
  pub requests: u64,
  pub input_tokens: u64,
  pub output_tokens: u64,
  pub cached_tokens: u64,
}

pub fn usage() -> Result<Vec<UsageSummary>> {
  let paths = crate::config::load()?.service().persistence().resolve_paths()?;
  Ok(
    tokn_viewer::trends_model_usage(&paths, Duration::from_secs(24 * 60 * 60))?
      .into_iter()
      .map(|row| UsageSummary {
        account: row.account,
        provider: row.provider,
        model: row.model,
        requests: row.count,
        input_tokens: row.input_tokens,
        output_tokens: row.output_tokens,
        cached_tokens: row.cached_tokens,
      })
      .collect(),
  )
}

pub fn daily_activity() -> Result<Vec<tokn_viewer::DailyActivity>> {
  let paths = crate::config::load()?.service().persistence().resolve_paths()?;
  Ok(tokn_viewer::trends_activity(&paths)?)
}

pub fn storage_summary() -> Result<tokn_viewer::StorageSummary> {
  let paths = crate::config::load()?.service().persistence().resolve_paths()?;
  Ok(tokn_viewer::storage_summary(&paths)?)
}
