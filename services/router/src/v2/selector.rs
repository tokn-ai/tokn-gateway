use async_trait::async_trait;
use smol_str::SmolStr;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokn_accounts::link::{AccountPoolRuntimes, PoolAcquire};
use tokn_accounts::selection::provider_allowed;
use tokn_core::provider::ProviderRequestKind;
use tokn_core::request_event::{RecordEvent, RoutingOutcome, RoutingRecord};
use tokn_policy::{AccountPoolId, ProviderId, RelayDestination, RelayRoute};
use tokn_requests::event::Stage;
use tokn_requests::pipeline::ctx::PipelineCtx;
use tokn_requests::pipeline::error::{PipelineError, RequestsError};
use tokn_requests::pipeline::stages::{
  BuiltHeaders, ConvertedRequest, Extracted, ResolveStage, Resolved, ResolvedRoute, SendStage, SentResponse,
};
use tokn_requests::send_policy::AccountFeedbackPolicy;
use tokn_requests::stages::{resolve::proxy::keys as proxy_keys, ProxyResolve, ProxySend};
use tokn_requests::v2::selection::{allowed_provider_ids, invalid_route_request, ClientResolve, SelectionState};

pub(super) const V2_PROXY_ORIGIN_KEY: &str = "v2.proxy.origin";

pub(super) struct ProxyRouting {
  pub profile_id: SmolStr,
  pub route_id: SmolStr,
  pub mode: &'static str,
}

impl ProxyRouting {
  fn record(&self, ctx: &PipelineCtx, routing: RoutingOutcome) {
    ctx.emit_record(RecordEvent::Routing(RoutingRecord {
      profile_id: self.profile_id.clone(),
      route_id: self.route_id.clone(),
      mode: SmolStr::new_static(self.mode),
      routing,
    }));
  }

  fn rejected(&self, ctx: &PipelineCtx, error: PipelineError) -> PipelineError {
    self.record(
      ctx,
      match error.inner() {
        RequestsError::ProviderAccessDenied => RoutingOutcome::AccessDenied,
        RequestsError::NoProviderAccount { .. } => RoutingOutcome::NoEligibleAccount,
        _ => RoutingOutcome::InvalidRoute,
      },
    );
    error
  }
}

pub(super) struct V2ClientResolve {
  history: ProxyRouting,
  fixed_provider: Option<ProviderId>,
  allowed_origins: Option<BTreeMap<String, ProviderId>>,
}

impl V2ClientResolve {
  pub(super) fn new(history: ProxyRouting, fixed_provider: Option<ProviderId>) -> Self {
    Self {
      history,
      fixed_provider,
      allowed_origins: None,
    }
  }

  pub(super) fn with_allowed_origins(mut self, origins: Option<BTreeMap<String, ProviderId>>) -> Self {
    self.allowed_origins = origins;
    self
  }
}

#[async_trait]
impl ResolveStage for V2ClientResolve {
  async fn resolve(&self, ctx: &PipelineCtx, extracted: &Extracted) -> Result<Resolved, PipelineError> {
    let provider = self.fixed_provider.as_ref().or_else(|| {
      self
        .allowed_origins
        .as_ref()?
        .get(ctx.config.get_str(V2_PROXY_ORIGIN_KEY)?)
    });
    let result = self
      .resolve_client(ctx, extracted, provider)
      .await
      .map_err(|error| self.history.rejected(ctx, error))?;
    self.history.record(
      ctx,
      RoutingOutcome::Selected {
        provider_id: provider.map(|id| SmolStr::new(id.as_str())),
      },
    );
    Ok(result)
  }
}

impl V2ClientResolve {
  async fn resolve_client(
    &self,
    ctx: &PipelineCtx,
    extracted: &Extracted,
    provider: Option<&ProviderId>,
  ) -> Result<Resolved, PipelineError> {
    if self.allowed_origins.is_some() {
      let allowed = allowed_provider_ids(ctx)?;
      if !provider.is_some_and(|id| provider_allowed(id.as_str(), allowed.as_ref())) {
        return Err(PipelineError::permanent(
          Stage::Resolve,
          RequestsError::ProviderAccessDenied,
        ));
      }
    }
    match &self.fixed_provider {
      Some(provider) => ClientResolve::new(provider.clone()).resolve(ctx, extracted).await,
      None => ProxyResolve.resolve(ctx, extracted).await,
    }
  }
}

pub(super) struct V2ProxyResolve {
  history: ProxyRouting,
  target: ProxyRelayTarget,
  state: Arc<SelectionState>,
}

enum ProxyRelayTarget {
  Fixed(ProviderId),
  FromOrigin(BTreeMap<String, ProviderId>),
}

impl V2ProxyResolve {
  pub(super) fn new(
    history: ProxyRouting,
    route: &RelayRoute,
    pool_id: &AccountPoolId,
    pools: &AccountPoolRuntimes,
    origins: BTreeMap<String, ProviderId>,
  ) -> anyhow::Result<(Self, Arc<SelectionState>)> {
    let pool = pools
      .runtime(pool_id)
      .cloned()
      .ok_or_else(|| anyhow::anyhow!("relay route references missing account pool '{pool_id}'"))?;
    let state = Arc::new(SelectionState::new(pool));
    let target = match route.destination() {
      RelayDestination::FixedProvider(provider) => ProxyRelayTarget::Fixed(provider.clone()),
      RelayDestination::Original => ProxyRelayTarget::FromOrigin(origins),
    };
    Ok((
      Self {
        history,
        target,
        state: state.clone(),
      },
      state,
    ))
  }

  fn provider<'a>(&'a self, ctx: &PipelineCtx) -> Result<&'a ProviderId, PipelineError> {
    match &self.target {
      ProxyRelayTarget::Fixed(provider) => Ok(provider),
      ProxyRelayTarget::FromOrigin(origins) => {
        let origin = ctx
          .config
          .get_str(V2_PROXY_ORIGIN_KEY)
          .ok_or_else(|| invalid_route_request("origin relay requires an admitted proxy origin"))?;
        origins
          .get(origin)
          .ok_or_else(|| invalid_route_request(format!("no configured provider owns proxy origin '{origin}'")))
      }
    }
  }
}

#[async_trait]
impl ResolveStage for V2ProxyResolve {
  async fn resolve(&self, ctx: &PipelineCtx, extracted: &Extracted) -> Result<Resolved, PipelineError> {
    let reject = |error| self.history.rejected(ctx, error);
    let provider = self.provider(ctx).map_err(reject)?;
    let allowed = allowed_provider_ids(ctx).map_err(reject)?;
    if !provider_allowed(provider.as_str(), allowed.as_ref()) {
      return Err(reject(PipelineError::permanent(
        Stage::Resolve,
        RequestsError::ProviderAccessDenied,
      )));
    }
    let binding = match self.state.pool().acquire(extracted.session_id.as_deref(), |binding| {
      binding.provider_id() == provider
    }) {
      PoolAcquire::Selected(binding) => binding,
      PoolAcquire::CoolingDown { retry_at, cause } => {
        let remaining = retry_at.saturating_duration_since(std::time::Instant::now());
        self
          .history
          .record(ctx, RoutingOutcome::unavailable(Some(remaining), cause));
        return Err(PipelineError::accounts_unavailable(Some(remaining)));
      }
      PoolAcquire::NoEligible => {
        return Err(reject(PipelineError::permanent(
          Stage::Resolve,
          RequestsError::NoProviderAccount {
            provider_id: SmolStr::new(provider.as_str()),
          },
        )));
      }
    };
    self.history.record(
      ctx,
      RoutingOutcome::Selected {
        provider_id: Some(SmolStr::new(provider.as_str())),
      },
    );
    let request_kind = ctx
      .request_endpoint
      .resolved()
      .map(ProviderRequestKind::Operation)
      .or_else(|| {
        ctx
          .config
          .get_str(proxy_keys::PATH)
          .map(ProviderRequestKind::from_provider_path)
      })
      .unwrap_or(ProviderRequestKind::Opaque);
    let route = match ctx.request_endpoint.resolved() {
      Some(endpoint) => ResolvedRoute::operation(endpoint, endpoint),
      None => ResolvedRoute::provider_traffic(request_kind),
    };
    Ok(Resolved {
      agent_id: extracted.agent_id.clone(),
      model: extracted.model.clone(),
      upstream_model: extracted.model.clone(),
      route,
      account_id: SmolStr::new(binding.account_id()),
      provider_id: SmolStr::new(binding.driver().info().id.as_str()),
      account_handle: binding.handle().clone(),
    })
  }
}

pub(super) struct ProxyPoolAwareSend {
  inner: ProxySend,
  state: Arc<SelectionState>,
}

impl ProxyPoolAwareSend {
  pub(super) fn new(http: reqwest::Client, state: Arc<SelectionState>) -> Self {
    Self {
      inner: ProxySend::forward_all_statuses(http),
      state,
    }
  }
}

#[async_trait]
impl SendStage for ProxyPoolAwareSend {
  async fn send(
    &self,
    ctx: &PipelineCtx,
    extracted: &Extracted,
    resolved: &Resolved,
    headers: &BuiltHeaders,
    body: &ConvertedRequest,
  ) -> Result<SentResponse, PipelineError> {
    let binding = self
      .state
      .binding_for_handle(&resolved.account_handle)
      .ok_or_else(|| invalid_route_request("selected account is not a member of the relay route's v2 account pool"))?;
    let result = self.inner.send(ctx, extracted, resolved, headers, body).await;
    self.state.record_send_result(
      AccountFeedbackPolicy::ForwardProxy,
      binding,
      extracted.session_id.as_deref(),
      &result,
    );
    result
  }
}
