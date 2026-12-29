//! Read-only summaries of the exact configuration snapshot shown by the editor.
use anyhow::{Context, Result};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};
use tokn_policy::{
  AccountSelectionStrategy, GatewayPlan, ManagedRetry, ModelSelector, OperationPolicy, ProviderSelector,
  QualificationNamespace, RelayCredentials, RelayDestination, RelayRetry, RoutePlan, WireIdentity,
};

#[derive(Debug, Serialize)]
pub struct RoutingOverview {
  pub profiles: Vec<RoutingProfileSummary>,
  pub routes: Vec<RoutingRouteSummary>,
  pub model_scores: Vec<RoutingModelScoreSummary>,
}

#[derive(Debug, Serialize)]
pub struct RoutingSource {
  pub path: String,
  pub section: String,
  pub generated: bool,
}

#[derive(Debug, Serialize)]
pub struct RoutingSummaryField {
  pub label: String,
  pub value: String,
}

#[derive(Debug, Serialize)]
pub struct RoutingProfileSummary {
  pub id: String,
  pub route_id: String,
  pub route_kind: String,
  pub api_path: Option<String>,
  pub source: RoutingSource,
  pub fields: Vec<RoutingSummaryField>,
}

#[derive(Debug, Serialize)]
pub struct RoutingRouteSummary {
  pub id: String,
  pub kind: String,
  pub target: String,
  pub source: RoutingSource,
  pub fields: Vec<RoutingSummaryField>,
  pub used_by: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RoutingModelScoreSummary {
  pub pattern: String,
  pub section: String,
  pub scores: Vec<RoutingProviderScore>,
}

#[derive(Debug, Serialize)]
pub struct RoutingProviderScore {
  pub provider: String,
  pub score: i32,
  pub source: RoutingSource,
}

fn field(label: &str, value: impl Into<String>) -> RoutingSummaryField {
  RoutingSummaryField {
    label: label.to_owned(),
    value: value.into(),
  }
}

fn section(group: &str, id: &str) -> String {
  format!("{group}.{}", toml_edit::Key::new(id))
}

fn source(path: &Path, section: String, generated: bool) -> RoutingSource {
  RoutingSource {
    path: path.display().to_string(),
    section,
    generated,
  }
}

fn model_scores(entries: &BTreeMap<String, BTreeMap<String, i32>>, primary: &Path) -> Vec<RoutingModelScoreSummary> {
  entries
    .iter()
    .map(|(pattern, scores)| {
      let section = section("model_scores", pattern);
      let scores = scores
        .iter()
        .map(|(provider, score)| RoutingProviderScore {
          provider: provider.clone(),
          score: *score,
          source: source(primary, section.clone(), false),
        })
        .collect();
      RoutingModelScoreSummary {
        pattern: pattern.clone(),
        section,
        scores,
      }
    })
    .collect()
}

fn join_names(values: impl Iterator<Item = impl AsRef<str>>, empty: &str) -> String {
  let values = values.map(|value| value.as_ref().to_owned()).collect::<Vec<_>>();
  if values.is_empty() {
    empty.to_owned()
  } else {
    values.join(", ")
  }
}

pub(super) fn summarize(path: &Path, contents: &str) -> Result<RoutingOverview> {
  let raw = tokn_config::v2::decode(contents, path)?;
  let compiled = tokn_config::v2::compile_config(&raw, path)?;
  let plan = compiled.gateway();
  let generated_default = raw.defaults.is_some();
  let authored_source = |group: &str, id: &str| {
    let generated = generated_default && id == "default";
    source(
      path,
      if generated {
        "defaults".to_owned()
      } else {
        section(group, id)
      },
      generated,
    )
  };

  let mut profiles = Vec::with_capacity(plan.profiles().len());
  for (id, profile) in plan.profiles() {
    let route = plan.route(profile.route()).context("Compiled profile has no route")?;
    let mut fields = vec![field(
      "Wire identity",
      match profile.wire_identity() {
        WireIdentity::None => "None".to_owned(),
        WireIdentity::ProviderDefault => "Provider default".to_owned(),
        WireIdentity::Named(id) => id.to_string(),
      },
    )];
    if let Some(pool_id) = profile.account_pool() {
      let pool = plan
        .account_pool(pool_id)
        .context("Compiled profile has no account pool")?;
      let accounts = pool.selector().accounts().map_or_else(
        || "All accounts".to_owned(),
        |accounts| join_names(accounts.iter().map(|id| id.as_str()), "No accounts"),
      );
      fields.extend([
        field("Account selection", accounts),
        field(
          "Pool strategy",
          match pool.strategy() {
            AccountSelectionStrategy::RoundRobin => "Round robin",
          },
        ),
        field(
          "Failure cooldown",
          format!("{} seconds", pool.failure_cooldown().as_secs()),
        ),
      ]);
      if let Some(affinity) = pool.session_affinity() {
        fields.push(field(
          "Session affinity",
          format!("{} seconds", affinity.ttl().as_secs()),
        ));
        fields.push(field(
          "Expired session retention",
          format!("{} seconds", affinity.expired_retention().as_secs()),
        ));
      }
    } else {
      fields.push(field("Account selection", "Client credentials · no account pool"));
    }
    if let Some(binding) = profile.api_binding() {
      fields.push(field(
        "API operations",
        join_names(binding.endpoints().iter().map(|id| id.as_str()), "None"),
      ));
    }
    profiles.push(RoutingProfileSummary {
      id: id.to_string(),
      route_id: profile.route().to_string(),
      route_kind: route_kind(route).to_owned(),
      api_path: profile.api_binding().map(|binding| binding.path().to_owned()),
      source: authored_source("profiles", id.as_str()),
      fields,
    });
  }

  let routes = plan
    .routes()
    .iter()
    .map(|(id, route)| {
      let (target, mut fields) = route_fields(plan, route);
      fields.push(field(
        "Provider restrictions",
        route.providers().map_or_else(
          || "All configured providers".to_owned(),
          |providers| join_names(providers.iter().map(|id| id.as_str()), "No providers"),
        ),
      ));
      RoutingRouteSummary {
        id: id.to_string(),
        kind: route_kind(route).to_owned(),
        target,
        source: authored_source("routes", id.as_str()),
        fields,
        used_by: plan
          .profiles()
          .iter()
          .filter(|(_, profile)| profile.route() == id)
          .map(|(id, _)| id.to_string())
          .collect(),
      }
    })
    .collect();
  Ok(RoutingOverview {
    profiles,
    routes,
    model_scores: model_scores(&raw.model_scores, path),
  })
}

fn route_kind(route: &RoutePlan) -> &'static str {
  match route {
    RoutePlan::Managed(_) => "managed",
    RoutePlan::Relay(_) => "relay",
  }
}

fn retry_policy(plan: &GatewayPlan, kind: &str, id: &tokn_policy::RetryPolicyId) -> String {
  let settings = plan
    .retry_policy(id)
    .map(|policy| {
      format!(
        " ({} retries, {} ms initial backoff)",
        policy.max_retries(),
        policy.initial_backoff().as_millis()
      )
    })
    .unwrap_or_default();
  format!("{kind} · {id}{settings}")
}

fn route_fields(plan: &GatewayPlan, route: &RoutePlan) -> (String, Vec<RoutingSummaryField>) {
  match route {
    RoutePlan::Managed(route) => {
      let target = match route.target().provider() {
        ProviderSelector::Any => "Automatic provider".to_owned(),
        ProviderSelector::Fixed(id) => id.to_string(),
      };
      let model = match route.target().model() {
        ModelSelector::Capability => "Model capability".to_owned(),
        ModelSelector::Qualified { namespace } => match namespace {
          QualificationNamespace::Driver => "Driver-qualified model".to_owned(),
          QualificationNamespace::Provider => "Provider-qualified model".to_owned(),
        },
        ModelSelector::Family(families) => families
          .iter()
          .map(|family| {
            format!(
              "{}: {}",
              family.name(),
              join_names(family.members().iter(), "No models")
            )
          })
          .collect::<Vec<_>>()
          .join("; "),
      };
      let retry = match route.retry() {
        ManagedRetry::Never => "Never".to_owned(),
        ManagedRetry::Recoverable(id) => retry_policy(plan, "Recoverable", id),
      };
      (
        target,
        vec![
          field("Model selection", model),
          field(
            "Operation handling",
            match route.operation() {
              OperationPolicy::Preserve => "Preserve",
              OperationPolicy::TranslateCompatible => "Translate compatible operations",
            },
          ),
          field("Credentials", "Profile account pool"),
          field("Retry", retry),
        ],
      )
    }
    RoutePlan::Relay(route) => {
      let target = match route.destination() {
        RelayDestination::Original => "Original request destination".to_owned(),
        RelayDestination::FixedProvider(id) => id.to_string(),
      };
      let retry = match route.retry() {
        RelayRetry::Never => "Never".to_owned(),
        RelayRetry::SafeMethods(id) => retry_policy(plan, "Safe methods", id),
        RelayRetry::Buffered(id) => retry_policy(plan, "Buffered replay", id),
      };
      (
        target,
        vec![
          field("Payload handling", "Preserve payload bytes"),
          field(
            "Credentials",
            match route.credentials() {
              RelayCredentials::Client => "Client credentials",
              RelayCredentials::AccountPool => "Profile account pool",
            },
          ),
          field("Retry", retry),
        ],
      )
    }
  }
}

#[cfg(test)]
mod tests;
