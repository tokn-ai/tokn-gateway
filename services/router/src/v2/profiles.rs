//! Gateway admission and profile wiring for one shared execution generation.

use super::{
  collect_profile, discovery, mounts, selector, LinkedRuntimes, PipelineMode, ProfileRuntime, ProxyDestination,
};
use selector::{ProxyPoolAwareSend, V2ClientResolve, V2ProxyResolve};
use smol_str::SmolStr;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokn_core::{account::AccountConfig, event::EventBus};
use tokn_policy::{GatewayPlan, ListenerPlan, ProfileId, ProviderId, RelayCredentials, RelayDestination, RoutePlan};
use tokn_requests::stages::{
  PassthroughBuildHeaders, PassthroughConvertRequest, PassthroughConvertResponse, PassthroughExtract, ProxySend,
};
use tokn_requests::v2::{wire_agent, HttpClients, PreparedExecution};
use tokn_requests::{Pipeline, Profile, RequestService, RetryPolicy};

pub(super) fn build_profile_runtimes(
  plan: &GatewayPlan,
  accounts: &[AccountConfig],
  events: Arc<EventBus>,
  outbound: &tokn_core::util::http::HttpClientOptions,
  mode: PipelineMode,
) -> anyhow::Result<LinkedRuntimes> {
  let mut reachable_profiles = BTreeSet::new();
  for listener in plan.listeners().values() {
    if let ListenerPlan::ForwardProxy(listener) = listener {
      collect_profile(listener.default_http_action(), &mut reachable_profiles);
      for binding in listener.http_bindings() {
        collect_profile(binding.action(), &mut reachable_profiles);
      }
    }
  }
  reachable_profiles.extend(
    plan
      .profiles()
      .iter()
      .filter(|(_, profile)| profile.api_binding().is_some())
      .map(|(id, _)| id.clone()),
  );

  let prepared = PreparedExecution::new(plan.execution().for_profiles(&reachable_profiles), accounts)?;
  let http = HttpClients::build(outbound)?;
  let discovery = Arc::new(discovery::DiscoveryRuntime::new(&prepared, http.managed.clone())?);
  let providers = prepared.providers();

  let mut profiles = BTreeMap::new();
  for profile_id in reachable_profiles {
    let profile_plan = plan
      .profile(&profile_id)
      .ok_or_else(|| anyhow::anyhow!("listener references missing profile '{profile_id}'"))?;
    let route = plan.route(profile_plan.route()).ok_or_else(|| {
      anyhow::anyhow!(
        "profile '{profile_id}' references missing route '{}'",
        profile_plan.route()
      )
    })?;
    let agent_id = wire_agent(profile_plan.wire_identity());
    let api = prepared.api_profile(&profile_id, &http, events.clone(), mode)?;
    let (proxy_service, proxy_destination) = match route {
      RoutePlan::Managed(_) => {
        let service = api
          .as_ref()
          .expect("managed profiles support API execution")
          .http_service()
          .clone();
        (service, ProxyDestination::Managed)
      }
      RoutePlan::Relay(route) => {
        let proxy_service =
          build_proxy_relay_service(&profile_id, route, &prepared, http.opaque.clone(), events.clone())?;
        let proxy_destination = match route.destination() {
          RelayDestination::Original => ProxyDestination::Original,
          RelayDestination::FixedProvider(provider) => {
            let destination = providers
              .destination(provider)
              .ok_or_else(|| anyhow::anyhow!("profile '{profile_id}' references missing provider '{provider}'"))?;
            ProxyDestination::Fixed {
              provider: destination.provider_id().clone(),
              driver: destination.driver_id().clone(),
              base: destination.target().base_url().clone(),
            }
          }
        };
        (proxy_service, proxy_destination)
      }
    };
    let runtime = ProfileRuntime {
      api,
      proxy_service,
      route_kind: route.kind(),
      record_mode: route.record_mode(),
      credential_policy: route.credential_policy(),
      agent_id,
      proxy_destination,
    };
    profiles.insert(profile_id, runtime);
  }
  Ok(LinkedRuntimes {
    profiles: Arc::new(profiles),
    discovery,
    mounts: Arc::new(mounts::ApiMounts::new(plan)?),
    provider_drivers: Arc::new(
      providers
        .destinations()
        .map(|(provider, destination)| (provider.clone(), destination.driver_id().clone()))
        .collect(),
    ),
  })
}

fn build_proxy_relay_service(
  profile_id: &ProfileId,
  route: &tokn_policy::RelayRoute,
  prepared: &PreparedExecution,
  http: reqwest::Client,
  events: Arc<EventBus>,
) -> anyhow::Result<tokn_service::HttpService> {
  let plan = prepared.rules();
  let profile_plan = plan
    .profile(profile_id)
    .ok_or_else(|| anyhow::anyhow!("missing profile '{profile_id}'"))?;
  let policy = plan.route(profile_plan.route()).expect("validated profile route");
  let retry = RetryPolicy::from_route(plan, policy)?;
  let name = format!("v2-{profile_id}-proxy");
  let history = selector::ProxyRouting {
    profile_id: SmolStr::new(profile_id.as_str()),
    route_id: SmolStr::new(profile_plan.route().as_str()),
    mode: policy.record_mode(),
  };
  let profile = match route.credentials() {
    RelayCredentials::AccountPool => {
      let account_pool = profile_plan
        .account_pool()
        .ok_or_else(|| anyhow::anyhow!("profile '{profile_id}' has no account pool"))?;
      let origins = match route.destination() {
        RelayDestination::FixedProvider(_) => BTreeMap::new(),
        RelayDestination::Original => provider_origins(prepared, account_pool, policy)?,
      };
      let (resolve, selection_state) = V2ProxyResolve::new(history, route, account_pool, prepared.pools(), origins)?;
      let build_headers = match route.destination() {
        RelayDestination::FixedProvider(_) => PassthroughBuildHeaders::router_auth(),
        RelayDestination::Original => PassthroughBuildHeaders::preserve_host_with_router_auth(),
      };
      Profile::full(
        name,
        Arc::new(PassthroughExtract),
        Arc::new(resolve),
        Arc::new(build_headers),
        Arc::new(PassthroughConvertRequest),
        Arc::new(ProxyPoolAwareSend::new(http, selection_state)),
        Arc::new(PassthroughConvertResponse::new()),
      )
    }
    RelayCredentials::Client => {
      let allowed_origins = if matches!(route.destination(), RelayDestination::Original) {
        policy
          .providers()
          .map(|ids| restricted_provider_origins(prepared, ids))
          .transpose()?
      } else {
        None
      };
      let fixed_provider = match route.destination() {
        RelayDestination::FixedProvider(provider) => Some(provider.clone()),
        RelayDestination::Original => None,
      };
      let build_headers = match route.destination() {
        RelayDestination::FixedProvider(_) => PassthroughBuildHeaders::new(),
        RelayDestination::Original => PassthroughBuildHeaders::preserve_host(),
      };
      Profile::full(
        name,
        Arc::new(PassthroughExtract),
        Arc::new(V2ClientResolve::new(history, fixed_provider).with_allowed_origins(allowed_origins)),
        Arc::new(build_headers),
        Arc::new(PassthroughConvertRequest),
        Arc::new(ProxySend::forward_all_statuses(http)),
        Arc::new(PassthroughConvertResponse::new()),
      )
    }
  };
  Ok(RequestService::http_from_pipeline(Arc::new(Pipeline::new_with_retry(
    Arc::new(profile),
    events,
    retry,
  ))))
}

fn provider_origins(
  prepared: &PreparedExecution,
  pool_id: &tokn_policy::AccountPoolId,
  route: &RoutePlan,
) -> anyhow::Result<BTreeMap<String, ProviderId>> {
  let runtime = prepared
    .pools()
    .runtime(pool_id)
    .ok_or_else(|| anyhow::anyhow!("origin relay references missing account pool '{pool_id}'"))?;
  // Membership already intersects enabled accounts and both pool selectors.
  let eligible = runtime
    .pool()
    .active()
    .iter()
    .chain(runtime.pool().fallback())
    .map(|account| account.binding().provider_id())
    .filter(|id| route.allows_provider(id))
    .cloned()
    .collect();
  restricted_provider_origins(prepared, &eligible)
}

fn restricted_provider_origins(
  prepared: &PreparedExecution,
  eligible: &BTreeSet<ProviderId>,
) -> anyhow::Result<BTreeMap<String, ProviderId>> {
  let mut origins = BTreeMap::new();
  for provider_id in eligible {
    let provider = prepared
      .rules()
      .provider(provider_id)
      .ok_or_else(|| anyhow::anyhow!("route references missing provider '{provider_id}'"))?;
    let target = prepared
      .providers()
      .target(provider_id)
      .ok_or_else(|| anyhow::anyhow!("route has no target for provider '{provider_id}'"))?;
    let mut claimed = provider
      .origins()
      .iter()
      .map(|origin| origin.as_str().to_string())
      .collect::<BTreeSet<_>>();
    claimed.insert(target.base_url().origin().to_string());
    for origin in claimed {
      if let Some(first) = origins.insert(origin.clone(), provider_id.clone()) {
        anyhow::bail!("proxy origin '{origin}' maps to both provider '{first}' and provider '{provider_id}'");
      }
    }
  }
  Ok(origins)
}
