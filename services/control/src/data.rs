use anyhow::Result;
use serde::Serialize;
use std::time::Duration;
use tokn_viewer::DbPaths;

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

pub fn usage(paths: &DbPaths) -> Result<Vec<UsageSummary>> {
  Ok(
    tokn_viewer::trends_model_usage(paths, Duration::from_secs(24 * 60 * 60))?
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

pub fn recent_requests(paths: &DbPaths, active_starts_ms: &[i64]) -> Result<Vec<tokn_viewer::RecentRequest>> {
  let now_ms: i64 = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)?
    .as_millis()
    .try_into()?;
  Ok(tokn_viewer::requests_in_window(
    &paths.requests_dir,
    now_ms - tokn_gateway::progress::RECENT_WINDOW_MS,
    now_ms,
    active_starts_ms,
  )?)
}
