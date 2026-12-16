use crate::cli::OutputFormat;
use anyhow::{ensure, Result};
use clap::Args;
use serde::Serialize;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;
use time::OffsetDateTime;
use tokn_core::request_event::{CooldownSource, RoutingOutcome};
use tokn_viewer::{RequestListOptions, RequestSummary, RoutingSummary};

#[derive(Args, Debug)]
pub struct RoutingArgs {
  /// UTC request day (YYYY-MM-DD). Defaults to today. Archives are supported.
  #[arg(long)]
  day: Option<String>,
  /// Search by request ID, session ID, or model.
  #[arg(long)]
  query: Option<String>,
  /// Only show failed attempts.
  #[arg(long)]
  errors_only: bool,
  /// Number of attempts, newest first.
  #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=500))]
  limit: u16,
  #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
  format: OutputFormat,
}

/// Keep context, headers, URLs and arbitrary upstream error bodies out of
/// diagnostic output. The selected provider can differ from the driver.
#[derive(Serialize)]
struct Attempt<'a> {
  ts: i64,
  request_id: &'a str,
  model: Option<&'a str>,
  response_status: Option<u16>,
  upstream_status: Option<u16>,
  failed: bool,
  #[serde(flatten)]
  history: &'a RoutingSummary,
}

impl<'a> From<&'a RequestSummary> for Attempt<'a> {
  fn from(row: &'a RequestSummary) -> Self {
    let response_status = row.inbound_resp_status.or(row.status);
    Self {
      ts: row.ts,
      request_id: &row.request_id,
      model: row.model.as_deref(),
      response_status,
      upstream_status: row.outbound_resp_status,
      failed: row.request_error.is_some()
        || response_status.is_some_and(|s| s >= 400)
        || row.outbound_resp_status.is_some_and(|s| s >= 400),
      history: &row.routing,
    }
  }
}

pub(super) fn run(config: Option<&Path>, args: RoutingArgs) -> Result<()> {
  let day = args.day.unwrap_or_else(|| OffsetDateTime::now_utc().date().to_string());
  ensure!(
    tokn_viewer::is_valid_request_day(&day),
    "expected a UTC day in YYYY-MM-DD format"
  );
  let paths = tokn_config::load_config(config)?
    .service()
    .persistence()
    .resolve_paths()?;
  let page = tokn_viewer::list_requests(
    &paths.requests_dir,
    &RequestListOptions {
      day: Some(day),
      limit: Some(args.limit.into()),
      errors_only: args.errors_only,
      query: args.query,
      ..Default::default()
    },
  )?;
  let rows: Vec<_> = page.requests.iter().map(Attempt::from).collect();
  let mut out = io::stdout().lock();
  match args.format {
    OutputFormat::Json => {
      serde_json::to_writer_pretty(&mut out, &rows)?;
      writeln!(out)?;
    }
    OutputFormat::Text => {
      if rows.is_empty() {
        writeln!(out, "(no matching requests)")?;
      }
      for row in rows {
        let timestamp = OffsetDateTime::from_unix_timestamp_nanos(i128::from(row.ts) * 1_000_000)
          .map(|ts| {
            format!(
              "{} {:02}:{:02}:{:02}.{:03}Z",
              ts.date(),
              ts.hour(),
              ts.minute(),
              ts.second(),
              ts.millisecond()
            )
          })
          .unwrap_or_else(|_| row.ts.to_string());
        let history = row.history;
        let mut line = format!(
          "{timestamp}  {}  {}  mode={}  profile={}  route={}  {}",
          row.request_id,
          row.model.unwrap_or("-"),
          history.mode.as_deref().unwrap_or("-"),
          history.profile_id.as_deref().unwrap_or("-"),
          history.route_id.as_deref().unwrap_or("-"),
          describe(history.decision.as_ref()),
        );
        if let Some(status) = row.upstream_status {
          line.push_str(&format!("  upstream={status}"));
        }
        if row.failed {
          line.push_str("  failed");
        }
        // Models and request IDs may originate with a client.
        line.retain(|c| !c.is_control());
        writeln!(out, "{line}")?;
      }
    }
  }
  Ok(())
}

fn describe(outcome: Option<&RoutingOutcome>) -> String {
  match outcome {
    Some(RoutingOutcome::Selected { provider_id }) => match provider_id {
      Some(provider) => format!("selected {provider}"),
      None => "original destination".into(),
    },
    Some(RoutingOutcome::CoolingDown { retry_after_ms, cause }) => {
      let remaining = humantime::format_duration(Duration::from_millis(*retry_after_ms));
      let mut text = format!("cooldown ({remaining} remaining at resolution)");
      if let Some(cause) = cause {
        let source = match cause.source {
          CooldownSource::Upstream => "upstream",
          CooldownSource::CredentialRefresh => "credential refresh",
        };
        text.push_str(&format!(" after {} {source} HTTP {}", cause.provider_id, cause.status));
      }
      text
    }
    Some(RoutingOutcome::Unavailable) => "accounts unavailable".into(),
    Some(RoutingOutcome::NoEligibleAccount) => "no eligible account".into(),
    Some(RoutingOutcome::AccessDenied) => "provider access denied".into(),
    Some(RoutingOutcome::InvalidRoute) => "invalid route".into(),
    Some(RoutingOutcome::ContinuationRejected) => "continuation rejected".into(),
    Some(RoutingOutcome::Rejected) => "routing rejected".into(),
    None => "decision not recorded".into(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::cli::{requests::RequestsCmd, Cli, Cmd};
  use clap::Parser;
  use tokn_core::request_event::CooldownCause;

  #[test]
  fn parses_filtered_request_history_and_rejects_unbounded_limits() {
    let args = [
      "tokn-router",
      "requests",
      "routing",
      "--query",
      "gpt-4o",
      "--day",
      "2026-07-14",
      "--errors-only",
      "--format",
      "json",
    ];
    let Cmd::Requests(RequestsCmd::Routing(options)) = Cli::try_parse_from(args).unwrap().cmd else {
      panic!("wrong command")
    };
    assert_eq!(options.query.as_deref(), Some("gpt-4o"));
    assert!(options.errors_only);
    assert_eq!(options.format, OutputFormat::Json);
    assert!(Cli::try_parse_from(args.into_iter().chain(["--limit", "0"])).is_err());
  }

  #[test]
  fn separates_cooldown_and_absent_history() {
    let outcome = RoutingOutcome::CoolingDown {
      retry_after_ms: 1250,
      cause: Some(CooldownCause {
        provider_id: "personal".into(),
        source: CooldownSource::CredentialRefresh,
        status: 503,
      }),
    };
    assert_eq!(
      describe(Some(&outcome)),
      "cooldown (1s 250ms remaining at resolution) after personal credential refresh HTTP 503"
    );
    assert_eq!(describe(None), "decision not recorded");
    assert_eq!(describe(Some(&RoutingOutcome::AccessDenied)), "provider access denied");
    assert_eq!(
      describe(Some(&RoutingOutcome::NoEligibleAccount)),
      "no eligible account"
    );
  }
}
