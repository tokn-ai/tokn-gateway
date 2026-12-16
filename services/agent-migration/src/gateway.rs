//! The parts of a compiled gateway that agent commands need.
use anyhow::{ensure, Context, Result};
use std::{
  collections::BTreeMap,
  net::SocketAddr,
  path::{Path, PathBuf},
};
use tokn_config::{v2, AgentConfig, DefaultsConfig, ModelFamily, ProfileConfig, RouteMode};
use tokn_core::AgentId;
use tokn_policy::{
  ClientAuthPlan, GatewayPlan, ListenerPlan, ModelSelector, ProviderSelector, RelayCredentials, RelayDestination,
  RoutePlan, WireIdentity,
};

pub(crate) struct Gateway {
  pub address: SocketAddr,
  pub requires_client_key: bool,
  pub defaults: DefaultsConfig,
  pub profiles: BTreeMap<String, ProfileConfig>,
  pub agents: BTreeMap<String, AgentConfig>,
}

impl Gateway {
  pub fn load(explicit: Option<&Path>) -> Result<(Self, PathBuf)> {
    let path = tokn_config::resolve_config_path(explicit)?;
    let mut gateway = Self::from_plan(&v2::load(&path)?)?;
    gateway.agents = crate::load_agent_config(&path)?.agents;
    Ok((gateway, path))
  }

  pub fn from_plan(plan: &GatewayPlan) -> Result<Self> {
    let mut listeners = plan.listeners().values().filter_map(|listener| match listener {
      ListenerPlan::LlmApi(api) => Some(api),
      ListenerPlan::ForwardProxy(_) => None,
    });
    let api = listeners
      .next()
      .context("agent integration requires an llm_api listener")?;
    ensure!(
      listeners.next().is_none(),
      "agent integration requires a single llm_api listener"
    );
    ensure!(
      api.bind().port() != 0,
      "agent integration requires a fixed llm_api port"
    );
    // Only the default profile's account pool can supply a main-account link.
    // With no default profile there is no implicit access to the auth store.
    let mut defaults = DefaultsConfig {
      providers: Some(Vec::new()),
      ..Default::default()
    };
    let mut profiles = BTreeMap::new();
    for (id, profile) in plan.profiles() {
      let route = plan.route(profile.route()).context("missing compiled route")?;
      let selector = profile
        .account_pool()
        .and_then(|id| plan.account_pool(id))
        .map(|pool| pool.selector());
      let accounts: Option<Vec<String>> = selector
        .and_then(|selector| selector.accounts())
        .map(|ids| ids.iter().map(ToString::to_string).collect());
      let mut providers: Option<Vec<String>> = route
        .providers()
        .map(|ids| ids.iter().map(ToString::to_string).collect());
      let mut families = Vec::new();
      let (mode, provider) = match route {
        RoutePlan::Managed(route) => {
          let mode = match route.target().model() {
            ModelSelector::Capability => RouteMode::Route,
            ModelSelector::Qualified { .. } => RouteMode::Exact,
            ModelSelector::Family(entries) => {
              families = entries
                .iter()
                .map(|family| ModelFamily {
                  name: family.name().to_string(),
                  members: family.members().iter().map(ToString::to_string).collect(),
                })
                .collect();
              RouteMode::Fuzzy
            }
          };
          let provider = match route.target().provider() {
            ProviderSelector::Any => None,
            ProviderSelector::Fixed(provider) => {
              providers = Some(vec![provider.to_string()]);
              Some(provider.to_string())
            }
          };
          (mode, provider)
        }
        RoutePlan::Relay(route) => {
          let provider = match route.destination() {
            RelayDestination::Original => None,
            RelayDestination::FixedProvider(provider) => Some(provider.to_string()),
          };
          (
            match route.credentials() {
              RelayCredentials::Client => RouteMode::Passthrough,
              RelayCredentials::AccountPool => RouteMode::Switch,
            },
            provider,
          )
        }
      };
      let agent_id = match profile.wire_identity() {
        WireIdentity::Named(name) => AgentId::from_slug(name.as_str()),
        _ => None,
      };
      if id.as_str() == "default" {
        let allowed_providers = plan
          .providers()
          .keys()
          .filter(|id| selector.is_some_and(|pool| pool.providers().is_none_or(|ids| ids.contains(*id))))
          .filter(|id| provider.as_deref().is_none_or(|fixed| id.as_str() == fixed))
          .filter(|id| route.allows_provider(id))
          .map(ToString::to_string)
          .collect();
        defaults = DefaultsConfig {
          mode,
          agent_id: agent_id.clone(),
          default_provider_id: provider.clone(),
          providers: Some(allowed_providers),
          accounts: accounts.clone(),
          model_families: families,
        };
      }
      profiles.insert(
        id.to_string(),
        ProfileConfig {
          mode: Some(mode),
          agent_id,
          default_provider_id: provider,
          providers,
          accounts,
          ..Default::default()
        },
      );
    }
    Ok(Self {
      address: api.bind(),
      requires_client_key: api.client_auth() == ClientAuthPlan::LocalKeys,
      defaults,
      profiles,
      agents: BTreeMap::new(),
    })
  }

  pub fn base_url(&self, profile: Option<&str>) -> String {
    match profile {
      Some(profile) => format!("http://{}/{profile}/v1", self.address),
      None => format!("http://{}/v1", self.address),
    }
  }
}

#[cfg(test)]
impl Default for Gateway {
  fn default() -> Self {
    Self {
      address: "127.0.0.1:4141".parse().unwrap(),
      requires_client_key: false,
      defaults: DefaultsConfig::default(),
      agents: BTreeMap::new(),
      profiles: BTreeMap::new(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn parse(policy: &str) -> Gateway {
    let raw = crate::TEST_GATEWAY.replace("[defaults]", policy);
    let plan = v2::parse(&raw, Path::new("config.toml")).unwrap();
    Gateway::from_plan(&plan).unwrap()
  }

  #[test]
  fn main_accounts_require_an_account_backed_default_profile() {
    for name in ["default", "named"] {
      let gateway = parse(&format!(
        r#"
[profiles.{name}]
route = "relay"
[routes.relay]
kind = "relay"
destination = {{ kind = "fixed_provider", provider = "openai" }}
credentials = {{ kind = "client" }}
"#
      ));
      assert!(gateway.defaults.providers.unwrap().is_empty());
    }
  }

  #[test]
  fn main_accounts_are_scoped_to_enabled_providers_and_the_default_pool() {
    let gateway = parse("[defaults]\n[providers.deepseek]\nenable = false");
    let providers = gateway.defaults.providers.unwrap();
    assert!(providers.iter().any(|id| id == "openai"));
    assert!(!providers.iter().any(|id| id == "deepseek"));
    let gateway = parse(
      r#"
[defaults]
providers = ["openai", "deepseek"]
provider = {kind = "fixed", provider = "openai"}
[defaults.account_pool]
accounts = ["main"]
"#,
    );
    assert_eq!(gateway.defaults.providers.unwrap(), ["openai"]);
    assert_eq!(gateway.defaults.accounts.unwrap(), ["main"]);
  }
}
