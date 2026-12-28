//! One request implementation for standard and injected platform services.
//!
//! Domain state and policy are shared. Only HTTP exchange I/O, clocks/timers,
//! and event delivery are supplied by the execution host.
use crate::interpretation::RequestInterpretation;
use crate::retry::{RetryFailure, RetryPolicy};
use crate::send_policy::{AccountFeedback, AccountFeedbackPolicy, ResponsePolicy, SendOutcome};
use alloc::{
  collections::{BTreeMap, BTreeSet},
  format,
  string::{String, ToString},
  vec::Vec,
};
use core::{fmt, time::Duration};
use serde_json::Value;
use tokn_accounts::{
  link::portable::{link_pool_metadata, link_provider_metadata, DestinationMetadata, ProviderMetadataGraph},
  native,
  pool_state::{AffinityPolicy, PoolState},
  selection::RouteSelection,
};
use tokn_core::content::{MediaKind, ProviderAssetReference};
use tokn_core::generation::{GenerationOptions, ReasoningEffort};
use tokn_core::request_event::{CooldownCause, CooldownSource, RecordEvent};
use tokn_core::{
  account::AccountConfig,
  headers::{HeaderMap, HeaderName, HeaderValue},
  provider::PreparedRequest,
  request_event::{RequestEventPayload, SentSummary, Stage, StageEvent},
  types::{Bytes, Shared, SmolStr},
  upstream_url::CleartextHttpPolicy,
  Endpoint,
};
use tokn_policy::{
  AccountPoolId, DriverId, ExecutionRules, ProviderId, RelayCredentials, RelayDestination, RoutePlan, WireIdentity,
};
use tokn_service::transport::{Request, ResponseHead, Transport};

pub mod continuation;
mod events;
mod media;
mod models;
use models::{ModelSnapshot, ModelSource};
#[cfg(all(test, feature = "std"))]
mod media_tests;
mod native_sse;
mod response;
mod routing;

pub use continuation::{
  ContinuationError, ContinuationPolicy, ContinuationStatus as ContinuationOutcome, ProviderOrigin, ProviderState,
};
use events::Observer;
pub use events::{Events, Lifecycle, StreamProgress};
use response::{read_all, read_error_body};
pub use response::{EventStream, Response, ResponseBody};

#[allow(async_fn_in_trait)]
pub trait Clock {
  fn now(&self) -> Duration;
  fn unix_seconds(&self) -> u64;
  fn unix_millis(&self) -> i64 {
    self.unix_seconds().saturating_mul(1_000).min(i64::MAX as u64) as i64
  }
  async fn sleep(&mut self, delay: Duration);
}

#[derive(Debug)]
pub enum ErrorKind {
  Other,
  UnknownProfile {
    profile: SmolStr,
  },
  InvalidRoute,
  NoAccount {
    model: SmolStr,
  },
  /// Earliest remaining cooldown at resolution time, independent of replay policy.
  AccountsUnavailable {
    retry_after: Option<Duration>,
    cause: Option<CooldownCause>,
  },
  ProviderAccessDenied,
  UpstreamStatus {
    status: u16,
    body: SmolStr,
  },
  Stopped,
  Preparation(crate::preparation::PreparationError),
  Continuation(ContinuationError),
}
#[derive(Debug)]
pub struct Error {
  pub stage: &'static str,
  pub message: SmolStr,
  pub recoverable: bool,
  pub stop: bool,
  pub kind: ErrorKind,
}
impl Error {
  pub fn new(stage: &'static str, message: impl fmt::Display) -> Self {
    Self {
      stage,
      message: SmolStr::new(message.to_string()),
      recoverable: false,
      stop: false,
      kind: ErrorKind::Other,
    }
  }
  fn with_kind(mut self, kind: ErrorKind) -> Self {
    self.kind = kind;
    self
  }

  /// Time remaining on the earliest eligible account cooldown at resolution.
  pub fn account_retry_after(&self) -> Option<Duration> {
    match self.kind {
      ErrorKind::AccountsUnavailable { retry_after, .. } => retry_after,
      _ => None,
    }
  }
}
impl fmt::Display for Error {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "[{}] {}", self.stage, self.message)
  }
}
impl core::error::Error for Error {}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
  pub max_response_bytes: usize,
  pub max_event_bytes: usize,
  pub max_error_body_bytes: usize,
  /// Maximum serialized native request/history and completed continuation
  /// checkpoint. Independent of the size allowed for a single response.
  pub max_checkpoint_bytes: usize,
}
impl Default for Limits {
  fn default() -> Self {
    Self {
      // Generated media may occupy one complete base64-bearing SSE event.
      max_response_bytes: 64 * 1024 * 1024,
      max_event_bytes: 32 * 1024 * 1024,
      max_error_body_bytes: 8 * 1024,
      max_checkpoint_bytes: 64 * 1024 * 1024,
    }
  }
}

/// Host-independent model evidence, including explicit empty capability lists.
#[derive(Clone, Debug, Default)]
pub struct ModelCapabilities {
  pub endpoints: Option<Vec<Endpoint>>,
  pub reasoning_efforts: Option<Vec<ReasoningEffort>>,
  pub reasoning_supported: Option<bool>,
  /// None means unknown; an empty list explicitly advertises no inputs.
  pub input_modalities: Option<Vec<MediaKind>>,
  /// None means unknown; an empty list explicitly advertises no outputs.
  pub output_modalities: Option<Vec<MediaKind>>,
}
pub type ModelInventory = BTreeMap<SmolStr, ModelCapabilities>;

/// Synchronous state transactions. Guards never escape into request I/O.
struct StateCell<T> {
  #[cfg(feature = "std")]
  inner: std::sync::Mutex<T>,
  #[cfg(not(feature = "std"))]
  inner: core::cell::RefCell<T>,
}
impl<T> StateCell<T> {
  fn new(value: T) -> Self {
    Self { inner: value.into() }
  }
  fn with<U>(&self, operation: impl FnOnce(&mut T) -> U) -> U {
    #[cfg(feature = "std")]
    {
      operation(&mut self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    #[cfg(not(feature = "std"))]
    {
      operation(&mut self.inner.borrow_mut())
    }
  }
}

struct CredentialState {
  account: AccountConfig,
  refreshing: bool,
  waiters: Vec<core::task::Waker>,
}
impl CredentialState {
  fn new(account: AccountConfig) -> Self {
    Self {
      account,
      refreshing: false,
      waiters: Vec::new(),
    }
  }
}
struct Pool {
  members: Vec<usize>,
  backend: PoolBackend,
}

// A standard session and the forward proxy hold the same linked runtime.
// Embedded execution owns only the portable state machine.
enum PoolBackend {
  Portable(StateCell<PoolState<usize>>),
  #[cfg(feature = "std")]
  Standard(Shared<tokn_accounts::link::AccountPoolRuntime>),
}

struct Binding {
  account: Shared<AccountConfig>,
  provider: ProviderId,
  driver: DriverId,
  driver_identity: SmolStr,
  base_url: String,
  models: StateCell<ModelSource>,
  credentials: StateCell<CredentialState>,
  cleartext: CleartextHttpPolicy,
}

impl Binding {
  #[cfg(all(test, feature = "std"))]
  fn model_snapshot(&self) -> Shared<ModelSnapshot> {
    // Release the binding lock before any provider-local rebuild.
    self.models.with(|source| source.clone()).snapshot()
  }

  fn continuation_origin(&self, endpoint: Endpoint, model: &str) -> ProviderOrigin {
    ProviderOrigin::new(
      self.provider.as_str(),
      self.driver.as_str(),
      self.account.id.as_str(),
      &self.base_url,
      endpoint,
      model,
    )
    .with_provider_account_id(self.account.provider_account_id.as_deref())
  }
}

/// Linked v2 resources and transactionally shared mutable account state.
pub struct ExecutionState {
  plan: ExecutionRules,
  destinations: BTreeMap<ProviderId, DestinationMetadata>,
  bindings: Vec<Binding>,
  pools: BTreeMap<AccountPoolId, Pool>,
}
impl ExecutionState {
  pub fn rules(&self) -> &ExecutionRules {
    &self.plan
  }

  pub fn new(plan: ExecutionRules, accounts: Vec<AccountConfig>) -> Result<Self, Error> {
    Self::with_models(plan, accounts, BTreeMap::new())
  }
  pub fn with_models(
    plan: ExecutionRules,
    accounts: Vec<AccountConfig>,
    models: BTreeMap<ProviderId, ModelInventory>,
  ) -> Result<Self, Error> {
    let metadata = link_provider_metadata(&plan, &accounts, native::provider_default_base_url)
      .map_err(|e| Error::new("config", e))?;
    Self::validate_profiles(&plan, &metadata)?;
    let mut pools = BTreeMap::new();
    for (id, policy) in link_pool_metadata(&plan, &metadata).map_err(|e| Error::new("config", e))? {
      let affinity = policy
        .session_affinity()
        .map(|p| AffinityPolicy::new(p.ttl(), p.expired_retention()));
      let state = PoolState::new(
        policy.active().to_vec(),
        policy.fallback().to_vec(),
        policy.failure_cooldown(),
        affinity,
      )
      .map_err(|e| Error::new("config", e))?;
      pools.insert(
        id,
        Pool {
          members: policy.active().iter().chain(policy.fallback()).copied().collect(),
          backend: PoolBackend::Portable(StateCell::new(state)),
        },
      );
    }
    Ok(Self::from_metadata(
      plan,
      &metadata,
      |i| Shared::new(accounts[i].clone()),
      models
        .into_iter()
        .map(|(id, entries)| (id, ModelSource::supplied(entries)))
        .collect(),
      pools,
    ))
  }

  #[cfg(feature = "std")]
  pub(crate) fn from_standard(
    plan: ExecutionRules,
    providers: &tokn_accounts::link::ProviderGraph,
    runtimes: &tokn_accounts::link::AccountPoolRuntimes,
  ) -> Result<Self, Error> {
    let metadata = providers.metadata();
    Self::validate_profiles(&plan, metadata)?;
    let pools = runtimes
      .runtimes()
      .map(|(id, runtime)| {
        let pool = runtime.pool();
        let members = pool
          .active()
          .iter()
          .chain(pool.fallback())
          .map(|account| account.binding().binding_index())
          .collect();
        (
          id.clone(),
          Pool {
            members,
            backend: PoolBackend::Standard(runtime.clone()),
          },
        )
      })
      .collect();
    // The linked target and its model cache are shared by every account
    // under this configured provider, even when a driver serves many targets.
    let mut models = BTreeMap::new();
    for binding in providers.bindings() {
      models
        .entry(binding.provider_id().clone())
        .or_insert_with(|| ModelSource::live(binding.driver().clone()));
    }
    let accounts = providers.accounts();
    Ok(Self::from_metadata(
      plan,
      metadata,
      |i| accounts.as_slice()[i].config().clone(),
      models,
      pools,
    ))
  }

  fn validate_profiles(plan: &ExecutionRules, metadata: &ProviderMetadataGraph) -> Result<(), Error> {
    for (id, profile) in plan.profiles() {
      let route = plan
        .route(profile.route())
        .ok_or_else(|| Error::new("config", format!("profile '{id}' references an unknown route")))?;
      if route.header_patches().is_some() {
        return Err(Error::new(
          "config",
          format!("profile '{id}' uses unsupported header patches"),
        ));
      }
      RetryPolicy::from_route(plan, route).map_err(|error| Error::new("config", format!("profile '{id}': {error}")))?;
      if let RoutePlan::Relay(relay) = route {
        if let RelayDestination::FixedProvider(provider) = relay.destination() {
          if metadata.destination(provider).is_none() {
            return Err(Error::new(
              "config",
              format!("profile '{id}' references an unknown provider"),
            ));
          }
        }
        if matches!(relay.credentials(), RelayCredentials::Client) {
          continue;
        }
      }
      let pool = profile
        .account_pool()
        .ok_or_else(|| Error::new("config", format!("profile '{id}' has no account pool")))?;
      if plan.account_pool(pool).is_none() {
        return Err(Error::new(
          "config",
          format!("profile '{id}' references an unknown account pool"),
        ));
      }
    }
    Ok(())
  }

  fn from_metadata(
    plan: ExecutionRules,
    metadata: &ProviderMetadataGraph,
    account: impl Fn(usize) -> Shared<AccountConfig>,
    models: BTreeMap<ProviderId, ModelSource>,
    pools: BTreeMap<AccountPoolId, Pool>,
  ) -> Self {
    let destinations = metadata
      .destinations()
      .map(|(id, destination)| (id.clone(), destination.clone()))
      .collect::<BTreeMap<_, _>>();
    let bindings = metadata
      .bindings()
      .iter()
      .map(|binding| {
        let provider = binding.provider_id();
        let destination = &destinations[provider];
        let account = account(binding.account_order());
        Binding {
          account: account.clone(),
          provider: provider.clone(),
          driver: binding.driver_id().clone(),
          driver_identity: SmolStr::new(binding.driver_identity()),
          base_url: destination.base_url().to_string(),
          models: StateCell::new(
            models
              .get(provider)
              .cloned()
              .unwrap_or_else(|| ModelSource::supplied(ModelInventory::new())),
          ),
          credentials: StateCell::new(CredentialState::new((*account).clone())),
          cleartext: destination.cleartext_policy(),
        }
      })
      .collect();
    Self {
      plan,
      destinations,
      bindings,
      pools,
    }
  }

  pub fn set_binding_models(&self, provider: &ProviderId, account_id: &str, models: ModelInventory) {
    if let Some(binding) = self
      .bindings
      .iter()
      .find(|binding| &binding.provider == provider && binding.account.id == account_id)
    {
      binding.models.with(|current| *current = ModelSource::supplied(models));
    }
  }
  fn record_feedback(
    &self,
    pool: &AccountPoolId,
    index: usize,
    session: Option<&str>,
    now: Duration,
    failure: Option<(CooldownSource, u16)>,
  ) -> Result<(), Error> {
    let pool = &self.pools[pool];
    let cause = failure.map(|(source, status)| CooldownCause {
      provider_id: SmolStr::new(self.bindings[index].provider.as_str()),
      source,
      status,
    });
    match &pool.backend {
      #[cfg(feature = "std")]
      PoolBackend::Standard(standard) => {
        let binding = &self.bindings[index];
        let key = tokn_accounts::link::ProviderBindingKey::new(binding.provider.clone(), binding.account.id.as_str());
        match cause {
          None => standard.record_success(session, &key),
          Some(cause) => standard.record_failure_with_cause(&key, cause).map(|_| ()),
        }
        .map_err(|error| Error::new("send", error))
      }
      PoolBackend::Portable(state) => state
        .with(|state| match cause {
          None => state.record_success(now, session, &index),
          Some(cause) => state.record_failure_with_cause(now, &index, Some(cause)).map(|_| ()),
        })
        .map_err(|error| Error::new("send", error)),
    }
  }
}

pub struct RequestInput {
  pub endpoint: Endpoint,
  pub body: Value,
  pub headers: HeaderMap,
  pub raw_body: Bytes,
  pub decoded_body: Bytes,
  pub request_id: String,
  pub profile: Option<String>,
  pub generation_options: Option<GenerationOptions>,
  pub allowed_providers: Option<BTreeSet<String>>,
  /// Explicit in-process destination, still subject to the route and access policy.
  pub requested_provider: Option<ProviderId>,
  pub content_encoding: Option<String>,
  pub method: &'static str,
  pub dry_run: bool,
  /// Native continuation controls, carried outside the ordinary HTTP payload.
  pub continuation: Option<ContinuationRequest>,
  /// Origin-scoped resource handles referenced by the SDK's typed content.
  /// They are never serialized into the upstream HTTP payload.
  pub media_assets: Vec<ProviderAssetReference>,
}

#[derive(Clone, Debug, Default)]
pub struct ContinuationRequest {
  pub state: Option<ProviderState>,
  pub policy: ContinuationPolicy,
  /// Fresh input in the inbound endpoint shape, after validating the covered history.
  pub suffix: Option<Value>,
  /// The main body contains only a fresh suffix because portable history cannot
  /// be encoded for this operation. Native replay remains possible; restart does not.
  pub restart_unavailable: bool,
}

#[derive(Clone, Debug)]
pub struct ContinuationResponse {
  pub state: ProviderState,
  pub outcome: ContinuationOutcome,
}
impl RequestInput {
  pub fn new(endpoint: Endpoint, body: Value, headers: HeaderMap, request_id: String) -> Self {
    let raw_body = Bytes::from(serde_json::to_vec(&body).expect("JSON serializes"));
    let content_encoding = headers.get("content-encoding").map(|value| value.as_str().to_string());
    Self {
      endpoint,
      body,
      headers,
      decoded_body: raw_body.clone(),
      raw_body,
      request_id,
      profile: None,
      generation_options: None,
      allowed_providers: None,
      requested_provider: None,
      content_encoding,
      method: "POST",
      dry_run: false,
      continuation: None,
      media_assets: Vec::new(),
    }
  }
}

/// An exchange is closed on every exit, including cancellation and unwinding.
struct Exchange<T: Transport>(T);
impl<T: Transport> core::ops::Deref for Exchange<T> {
  type Target = T;
  fn deref(&self) -> &T {
    &self.0
  }
}
impl<T: Transport> core::ops::DerefMut for Exchange<T> {
  fn deref_mut(&mut self) -> &mut T {
    &mut self.0
  }
}
impl<T: Transport> Drop for Exchange<T> {
  fn drop(&mut self) {
    self.0.close_response();
  }
}

#[derive(Clone)]
enum Target {
  Account {
    binding: usize,
    pool: AccountPoolId,
    models: Shared<ModelSnapshot>,
  },
  Client,
}
#[derive(Clone)]
pub struct Resolved {
  target: Target,
  provider: ProviderId,
  endpoint: Endpoint,
  model: SmolStr,
  wire_identity: WireIdentity,
  opaque: bool,
  continuation_compatible: bool,
}

impl Resolved {
  fn is_switch(&self) -> bool {
    self.opaque && matches!(self.target, Target::Account { .. })
  }
}

pub struct Converted {
  prepared: PreparedRequest,
  shaped_body: Value,
  upstream_stream: bool,
}

pub struct Session<T: Transport, C: Clock, E: Events> {
  state: Shared<ExecutionState>,
  transport: Option<Exchange<T>>,
  observer: Option<Observer<C, E>>,
  input: RequestInput,
  limits: Limits,
  attempt: u32,
  retry: RetryPolicy,
  /// Bindings that failed before receiving a status on this request only.
  transport_failures: BTreeSet<usize>,
  terminal: bool,
  stage: Stage,
  native_request: Option<Value>,
  continuation_outcome: Option<ContinuationOutcome>,
}
impl<T: Transport, C: Clock, E: Events> Session<T, C, E> {
  pub fn new(state: Shared<ExecutionState>, input: RequestInput, transport: T, clock: C, events: E) -> Self {
    Self {
      state,
      input,
      transport: Some(Exchange(transport)),
      observer: Some(Observer { clock, events }),
      limits: Limits::default(),
      attempt: 0,
      retry: RetryPolicy::default(),
      transport_failures: BTreeSet::new(),
      terminal: false,
      stage: Stage::Extract,
      native_request: None,
      continuation_outcome: None,
    }
  }
  pub fn with_limits(mut self, limits: Limits) -> Self {
    self.limits = limits;
    self
  }
  pub async fn run(self) -> Result<Response<T, C, E>, Error> {
    crate::driver::run(self).await
  }
  fn observer(&self) -> &Observer<C, E> {
    self.observer.as_ref().expect("session owns observer")
  }
}
impl<T: Transport, C: Clock, E: Events> Session<T, C, E> {
  fn record_response(&self, target: &Target, session_id: Option<&str>, status: u16) -> Result<(), Error> {
    let Target::Account { binding, pool, .. } = target else {
      return Ok(());
    };
    let failure = match AccountFeedbackPolicy::Api.feedback(SendOutcome::Response { status }) {
      AccountFeedback::None => return Ok(()),
      AccountFeedback::Success => None,
      AccountFeedback::Failure => Some((CooldownSource::Upstream, status)),
    };
    let now = self.observer().clock.now();
    self.state.record_feedback(pool, *binding, session_id, now, failure)
  }

  fn template_vars(&self) -> tokn_core::headers::TemplateVars {
    let mut vars = tokn_headers::inbound::build_template_vars(&self.input.headers);
    vars
      .request_id
      .get_or_insert_with(|| SmolStr::new(&self.input.request_id));
    vars
  }

  fn header_identity(&self, resolved: &Resolved) -> tokn_core::AgentId {
    self
      .wire_identity(resolved)
      .or_else(|| {
        tokn_core::AgentId::provider_default(self.state.destinations[&resolved.provider].driver_id().as_str())
      })
      .unwrap_or_default()
  }

  fn wire_identity(&self, resolved: &Resolved) -> Option<tokn_core::AgentId> {
    crate::preparation::wire_identity(
      self.state.destinations[&resolved.provider].driver_id().as_str(),
      &resolved.wire_identity,
    )
  }

  fn continuation_error(stage: &'static str, error: ContinuationError) -> Error {
    Error::new(stage, error).with_kind(ErrorKind::Continuation(error))
  }

  fn provider_origin(&self, resolved: &Resolved) -> ProviderOrigin {
    let Target::Account { binding, .. } = resolved.target else {
      unreachable!("native continuation requires account credentials")
    };
    let binding = &self.state.bindings[binding];
    binding.continuation_origin(resolved.endpoint, resolved.model.as_str())
  }

  fn shape_managed_body(&self, resolved: &Resolved, body: &Value) -> Result<Value, Error> {
    let Target::Account {
      binding, ref models, ..
    } = resolved.target
    else {
      unreachable!("managed request requires an account")
    };
    let binding = &self.state.bindings[binding];
    let metadata = models.entries.get(&resolved.model);
    let body = crate::preparation::prepare_managed_body(
      self.input.endpoint,
      body,
      crate::preparation::GenerationTarget {
        endpoint: resolved.endpoint,
        provider_id: binding.driver.as_str(),
        model: &resolved.model,
        reasoning_efforts: metadata.and_then(|m| m.reasoning_efforts.as_deref()),
        reasoning_supported: metadata.and_then(|m| m.reasoning_supported),
      },
      self.input.generation_options.as_ref(),
    )
    .map_err(|error| Error::new("convert_request", &error).with_kind(ErrorKind::Preparation(error)))?;
    let mut body = native::transform_body(
      binding.driver.as_str(),
      resolved.endpoint,
      body,
      metadata.and_then(|m| m.reasoning_supported),
    )
    .map_err(|error| Error::new("convert_request", error))?;
    if self.input.continuation.is_some() && resolved.endpoint == Endpoint::Responses {
      let include = body
        .as_object_mut()
        .ok_or_else(|| {
          Self::continuation_error(
            "convert_request",
            ContinuationError::InvalidState("native request is not an object"),
          )
        })?
        .entry("include")
        .or_insert_with(|| Value::Array(Vec::new()));
      let include = include.as_array_mut().ok_or_else(|| {
        Self::continuation_error(
          "convert_request",
          ContinuationError::InvalidState("Responses include must be an array"),
        )
      })?;
      if !include.iter().any(|value| value == "reasoning.encrypted_content") {
        include.push(Value::String("reasoning.encrypted_content".into()));
      }
    }
    Ok(body)
  }
}

// Cancellation releases refresh ownership and wakes waiting request futures.
// Wakers run after the state transaction, so reentrant executors cannot deadlock.
struct CredentialLease<'a>(&'a StateCell<CredentialState>);
impl Drop for CredentialLease<'_> {
  fn drop(&mut self) {
    let waiters = self.0.with(|state| {
      state.refreshing = false;
      core::mem::take(&mut state.waiters)
    });
    for waiter in waiters {
      waiter.wake();
    }
  }
}

impl<T: Transport, C: Clock, E: Events> Session<T, C, E> {
  async fn ensure_credentials(&mut self, index: usize, pool: &AccountPoolId) -> Result<AccountConfig, Error> {
    use core::task::Poll;
    let shared = self.state.clone();
    let binding = &shared.bindings[index];
    let decision = core::future::poll_fn(|context| {
      binding.credentials.with(|state| {
        if state.refreshing {
          if !state.waiters.iter().any(|waiter| waiter.will_wake(context.waker())) {
            state.waiters.push(context.waker().clone());
          }
          return Poll::Pending;
        }
        let now = self.observer().clock.unix_seconds().min(i64::MAX as u64) as i64;
        let request =
          native::credential_refresh_request(binding.driver.as_str(), &state.account, now, binding.cleartext)
            .map_err(|error| Error::new("send", error));
        if matches!(&request, Ok(Some(_))) {
          state.refreshing = true;
        }
        Poll::Ready(request.map(|request| (state.account.clone(), request)))
      })
    })
    .await?;
    let (account, Some(request)) = decision else {
      return Ok(decision.0);
    };
    let lease = CredentialLease(&binding.credentials);
    self.stage = Stage::Send;
    let transport = self.transport.as_mut().expect("session owns transport");
    transport.configure_body_mode(false);
    let head = transport
      .send(Request {
        method: request.method,
        url: request.url,
        headers: request.headers,
        body: request.body,
      })
      .await
      .map_err(|source| {
        let mut error = Error::new("send", &source);
        error.recoverable = transport.recoverable(&source);
        if error.recoverable {
          self.transport_failures.insert(index);
        }
        error
      })?;
    if !(200..300).contains(&head.status) {
      let detail = read_error_body(&mut **transport, self.limits.max_error_body_bytes).await;
      transport.close_response();
      let mut error = Error::new("send", format!("credential exchange {}: {detail}", head.status));
      error.recoverable =
        crate::driver::classify_status(head.status) == crate::driver::StatusDisposition::RecoverableFailure;
      if error.recoverable {
        self.state.record_feedback(
          pool,
          index,
          None,
          self.observer().clock.now(),
          Some((CooldownSource::CredentialRefresh, head.status)),
        )?;
      }
      return Err(error);
    }
    let bytes = read_all(&mut **transport, self.limits.max_response_bytes)
      .await
      .map_err(|error| Error::new("send", error))?;
    transport.close_response();
    let now = self.observer().clock.unix_seconds().min(i64::MAX as u64) as i64;
    let update = native::decode_credential_refresh(binding.driver.as_str(), &bytes, now)
      .map_err(|error| Error::new("send", error))?;
    let mut account = account;
    account.access_token = Some(update.access_token);
    account.access_token_expires_at = Some(update.expires_at);
    binding.credentials.with(|state| state.account = account.clone());
    drop(lease);
    Ok(account)
  }
}

impl<T: Transport, C: Clock, E: Events> crate::driver::Session for Session<T, C, E> {
  type Extracted = RequestInterpretation;
  type Resolved = Resolved;
  type Headers = HeaderMap;
  type Converted = Converted;
  type Sent = (ResponseHead, Resolved, bool, bool);
  type Output = Response<T, C, E>;
  type Error = Error;

  fn start(&mut self, attempt: u32) {
    self.attempt = attempt;
    self.terminal = false;
    self.stage = Stage::Extract;
    self
      .observer()
      .emit_event(&self.input.request_id, self.attempt, Some(("started", None)), || {
        Some(RequestEventPayload::Stage(StageEvent::Started {
          request_endpoint: self.input.endpoint.into(),
        }))
      });
  }
  async fn extract(&mut self) -> Result<RequestInterpretation, Error> {
    self.stage = Stage::Extract;
    let relay = self
      .state
      .plan
      .profiles()
      .get(self.input.profile.as_deref().unwrap_or("default"))
      .and_then(|profile| self.state.plan.route(profile.route()))
      .is_some_and(|route| matches!(route, RoutePlan::Relay(_)));
    let extracted = if relay {
      let (interpreted, body) = RequestInterpretation::inspect_wire(
        &self.input.endpoint.into(),
        &self.input.headers,
        &self.input.decoded_body,
      );
      self.input.body = body;
      interpreted
    } else {
      RequestInterpretation::from_json(&self.input.endpoint.into(), &self.input.headers, &self.input.body)
    };
    self.emit_extracted(&extracted);
    Ok(extracted)
  }
  async fn resolve(&mut self, extracted: &RequestInterpretation) -> Result<Resolved, Error> {
    self.stage = Stage::Resolve;
    let state = self.state.clone();
    let profile = state
      .plan
      .profiles()
      .get(self.input.profile.as_deref().unwrap_or("default"))
      .ok_or_else(|| {
        Error::new(
          "resolve",
          format!(
            "unknown profile '{}'",
            self.input.profile.as_deref().unwrap_or("default")
          ),
        )
        .with_kind(ErrorKind::InvalidRoute)
      })?;
    let route = state
      .plan
      .route(profile.route())
      .ok_or_else(|| Error::new("resolve", "unknown route"))?;
    let result = self.resolve_route(extracted, profile, route);
    self.emit_routing(profile, route, &result);
    if let Ok(resolved) = &result {
      self.emit_resolved(extracted, resolved);
    }
    result
  }
  async fn build_headers(&mut self, _: &RequestInterpretation, resolved: &Resolved) -> Result<HeaderMap, Error> {
    self.stage = Stage::BuildHeaders;
    if resolved.opaque {
      let mut headers = crate::header_policy::passthrough_headers(&self.input.headers, false, !resolved.is_switch());
      headers.remove("content-length");
      headers.insert("x-request-id", self.input.request_id.clone());
      self.emit_headers(&headers, resolved);
      return Ok(headers);
    }
    let Target::Account { binding, .. } = resolved.target else {
      unreachable!("relays returned above")
    };
    let binding = &self.state.bindings[binding];
    let inbound = &self.input.headers;
    let mut vars = self.template_vars();
    let identity = self.wire_identity(resolved);
    let mut headers = crate::preparation::identity_headers(
      binding.driver.as_str(),
      identity.as_ref(),
      &mut vars,
      inbound,
      &self.input.request_id,
    );
    for (name, value) in &binding.account.headers {
      headers.insert(HeaderName::new(name.as_str()), HeaderValue::from_string(value.clone()));
    }
    headers.insert("x-request-id", self.input.request_id.clone());
    self.emit_headers(&headers, resolved);
    Ok(headers)
  }
  async fn convert_request(
    &mut self,
    extracted: &RequestInterpretation,
    resolved: &Resolved,
    headers: &HeaderMap,
  ) -> Result<Converted, Error> {
    self.stage = Stage::ConvertRequest;
    self.native_request = None;
    self.continuation_outcome = None;
    let destination = &self.state.destinations[&resolved.provider];
    let driver = destination.driver_id().as_str().to_string();
    let base_url = destination.base_url().as_str().to_string();
    let cleartext = destination.cleartext_policy();
    let mut prepared;
    let mut shaped;
    if resolved.opaque {
      crate::preparation::validate_relay_options(&driver, resolved.endpoint, self.input.generation_options.as_ref())
        .map_err(|error| Error::new("convert_request", error))?;
    }
    if resolved.opaque {
      shaped = self.input.body.clone();
      let segments = native::operation_segments(&driver, resolved.endpoint, &base_url).ok_or_else(|| {
        Error::new(
          "convert_request",
          "provider has no native path for this relay operation",
        )
      })?;
      prepared = tokn_core::provider::prepare_request_with_policy(
        &base_url,
        segments,
        resolved.endpoint,
        &shaped,
        headers.clone(),
        cleartext,
      )
      .map_err(|error| Error::new("convert_request", error))?;
    } else {
      let source = if resolved.continuation_compatible {
        self
          .input
          .continuation
          .as_ref()
          .and_then(|request| request.suffix.as_ref())
          .unwrap_or(&self.input.body)
      } else {
        &self.input.body
      };
      shaped = self.shape_managed_body(resolved, source)?;
      let segments = native::operation_segments(&driver, resolved.endpoint, &base_url)
        .ok_or_else(|| Error::new("convert_request", "provider has no native path for this operation"))?;
      prepared = tokn_core::provider::prepare_request_with_policy(
        &base_url,
        segments,
        resolved.endpoint,
        &shaped,
        headers.clone(),
        cleartext,
      )
      .map_err(|error| Error::new("convert_request", error))?;
    }
    if !resolved.is_switch() {
      crate::preparation::apply_compaction_priority(&driver, extracted.request_classification, &mut shaped);
    }
    if let Some(request) = &self.input.continuation {
      if let Some(state) = &request.state {
        let bytes = serde_json::to_vec(state).map_err(|error| Error::new("convert_request", error))?;
        if bytes.len() > self.limits.max_checkpoint_bytes {
          return Err(Self::continuation_error(
            "convert_request",
            ContinuationError::InvalidState("native history exceeds checkpoint byte limit"),
          ));
        }
      }
      let origin = self.provider_origin(resolved);
      let outcome = match &request.state {
        Some(state) if resolved.continuation_compatible => {
          match continuation::replay_at(state, &origin, &shaped, self.observer().clock.unix_seconds()) {
            Ok(body) => {
              shaped = body;
              ContinuationOutcome::Continued
            }
            Err(ContinuationError::Incompatible(_)) if request.policy == ContinuationPolicy::AllowRestart => {
              if request.restart_unavailable {
                return Err(Self::continuation_error(
                  "convert_request",
                  ContinuationError::Unsupported("portable media history cannot be encoded for restart"),
                ));
              }
              state
                .validate_restart()
                .map_err(|error| Self::continuation_error("convert_request", error))?;
              shaped = self.shape_managed_body(resolved, &self.input.body)?;
              crate::preparation::apply_compaction_priority(&driver, extracted.request_classification, &mut shaped);
              ContinuationOutcome::Restarted
            }
            Err(error) => return Err(Self::continuation_error("convert_request", error)),
          }
        }
        Some(_) => ContinuationOutcome::Restarted,
        None => ContinuationOutcome::Started,
      };
      self.continuation_outcome = Some(outcome);
    }
    let mut decoded = Bytes::from(serde_json::to_vec(&shaped).map_err(|error| Error::new("convert_request", error))?);
    if self.continuation_outcome.is_some() {
      if decoded.len() > self.limits.max_checkpoint_bytes {
        return Err(Self::continuation_error(
          "convert_request",
          ContinuationError::InvalidState("native request exceeds checkpoint byte limit"),
        ));
      }
      self.native_request = Some(shaped.clone());
    }
    prepared.body = if shaped == self.input.body {
      self.input.raw_body.clone()
    } else {
      match self
        .transport
        .as_ref()
        .expect("session owns transport")
        .encode_body(&decoded, self.input.content_encoding.as_deref())
      {
        Ok(body) => body,
        // Relay inspection is best-effort. An unsupported inbound coding must
        // not turn a transparent request into a failed compaction rewrite.
        Err(_) if resolved.opaque => {
          shaped = self.input.body.clone();
          decoded = self.input.decoded_body.clone();
          self.input.raw_body.clone()
        }
        Err(error) => return Err(Error::new("convert_request", error)),
      }
    };
    if prepared.body != self.input.raw_body {
      crate::header_policy::remove_body_digests(&mut prepared.headers);
    }
    if !resolved.is_switch() {
      crate::preparation::apply_compaction_priority_routing_hint(
        &driver,
        extracted.request_classification,
        &decoded,
        &mut prepared.headers,
      );
    }
    let upstream_stream = shaped.get("stream").and_then(Value::as_bool).unwrap_or(false);
    self.emit_converted_request(&prepared, &shaped, &decoded);
    Ok(Converted {
      prepared,
      shaped_body: shaped,
      upstream_stream,
    })
  }

  async fn send(
    &mut self,
    extracted: &RequestInterpretation,
    resolved: &Resolved,
    _headers: &HeaderMap,
    converted: &Converted,
  ) -> Result<Self::Sent, Error> {
    self.stage = Stage::Send;
    if self.input.dry_run {
      let mut error = Error::new("send", "request stopped before sending").with_kind(ErrorKind::Stopped);
      error.stop = true;
      return Err(error);
    }
    let mut prepared = converted.prepared.clone();
    if let Target::Account { binding, ref pool, .. } = resolved.target {
      let account = self.ensure_credentials(binding, pool).await?;
      self.stage = Stage::Send;
      let driver = self.state.bindings[binding].driver.as_str();
      let vars = self.template_vars();
      let agent_id = self.header_identity(resolved);
      let context = tokn_core::provider::HeaderPatchCtx {
        request_kind: tokn_core::provider::ProviderRequestKind::Operation(resolved.endpoint),
        body: &converted.shaped_body,
        bearer_token: native::credential(driver, &account),
        content_encoding: self.input.content_encoding.as_deref(),
        stream: extracted.stream,
        initiator: extracted.initiator.as_deref().unwrap_or("user"),
        inbound_headers: &self.input.headers,
        vars: &vars,
        agent_id: &agent_id,
      };
      if resolved.is_switch() {
        native::inject_credentials(driver, &mut prepared.headers, &context, &account)
      } else {
        native::patch_headers(driver, &mut prepared.headers, &context, &account)
      }
      .map_err(|error| Error::new("send", error))?;
    }
    let transport = self.transport.as_mut().expect("session owns transport");
    transport.configure_body_mode(resolved.opaque);
    prepared.headers.remove("host");
    prepared.headers.remove("content-length");
    if transport.response_is_decoded() {
      prepared.headers.insert(
        "accept-encoding",
        HeaderValue::from_string(transport.accept_encoding().to_string()),
      );
    }
    let request = Request {
      method: self.input.method,
      url: prepared.url,
      headers: prepared.headers,
      body: prepared.body,
    };
    self.observer.as_ref().expect("session owns observer").emit_event(
      &self.input.request_id,
      self.attempt,
      None,
      || {
        Some(RequestEventPayload::Record(RecordEvent::UpstreamReq {
          method: SmolStr::new(request.method),
          url: SmolStr::new(&request.url),
          headers: request.headers.clone(),
          body: request.body.clone(),
        }))
      },
    );
    let head = match transport.send(request).await {
      Ok(head) => head,
      Err(source) => {
        let mut error = Error::new("send", &source);
        error.recoverable = transport.recoverable(&source);
        if error.recoverable {
          if let Target::Account { binding, .. } = resolved.target {
            self.transport_failures.insert(binding);
          }
        }
        return Err(error);
      }
    };
    self.observer.as_ref().expect("session owns observer").emit_event(
      &self.input.request_id,
      self.attempt,
      None,
      || {
        Some(RequestEventPayload::Record(RecordEvent::UpstreamResp {
          status: head.status,
          headers: head.headers.clone(),
        }))
      },
    );
    // Account-credential API relays have the same failure policy as managed
    // API calls. Only client-credential relays forward every received status.
    let policy = match resolved.target {
      Target::Account { .. } => ResponsePolicy::Api,
      Target::Client => ResponsePolicy::ForwardAll,
    };
    let disposition = policy.classify_status(head.status);
    if disposition != crate::driver::StatusDisposition::Success {
      let detail = read_error_body(&mut **transport, self.limits.max_error_body_bytes).await;
      self.record_response(&resolved.target, extracted.session_id.as_deref(), head.status)?;
      self
        .observer()
        .emit_event(&self.input.request_id, self.attempt, None, || {
          Some(RequestEventPayload::Record(RecordEvent::UpstreamBody {
            body: Bytes::copy_from_slice(detail.as_bytes()),
            error: None,
          }))
        });
      let mut error =
        Error::new("send", format!("upstream {}: {detail}", head.status)).with_kind(ErrorKind::UpstreamStatus {
          status: head.status,
          body: SmolStr::new(&detail),
        });
      error.recoverable = disposition == crate::driver::StatusDisposition::RecoverableFailure;
      return Err(error);
    }
    self.record_response(&resolved.target, extracted.session_id.as_deref(), head.status)?;
    self.emit_stage(Stage::Send, || {
      StageEvent::Send(SentSummary {
        status: head.status,
        headers: head.headers.clone(),
        upstream_endpoint: Some(resolved.endpoint),
        stream: extracted.stream,
      })
    });
    Ok((head, resolved.clone(), extracted.stream, converted.upstream_stream))
  }
  async fn convert_response(mut self, sent: Self::Sent) -> Result<Self::Output, Error> {
    self.stage = Stage::ConvertResponse;
    let result = self.finish_response(sent).await;
    if let Err(error) = &result {
      self.report_failure(error, false);
    }
    result
  }
  fn failed(&mut self, attempt: u32, error: &Error) -> Option<Duration> {
    self.report_failure(error, true);
    self.retry.next_delay(
      attempt,
      RetryFailure {
        send_stage: error.stage == "send",
        recoverable: error.recoverable,
        stop: error.stop,
      },
      Some(self.input.method),
    )
  }
  async fn sleep(&mut self, delay: Duration) {
    self
      .observer
      .as_mut()
      .expect("session owns observer")
      .clock
      .sleep(delay)
      .await;
  }
}
impl<T: Transport, C: Clock, E: Events> Drop for Session<T, C, E> {
  fn drop(&mut self) {
    if !self.terminal {
      self.report_failure(
        &Error::new(self.stage.as_str(), "pipeline attempt cancelled before completion"),
        false,
      );
    }
  }
}

#[cfg(all(test, feature = "std"))]
mod credential_tests;
