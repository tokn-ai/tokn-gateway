//! Adapt profile bindings, request constraints and the pool's clock to the
//! shared route selector. Account eligibility always sees the entire pool.

use super::*;
use tokn_accounts::selection::{decide_route, CandidateBinding, RouteDecision, SelectionRequest};

impl CandidateBinding for Binding {
  fn provider_id(&self) -> &ProviderId {
    &self.provider
  }
  fn driver_id(&self) -> &DriverId {
    &self.driver
  }
  fn has_model(&self, model: &str) -> bool {
    model.is_empty() || self.models.with(|models| models.contains_key(model))
  }
  fn supports(&self, model: &str, endpoint: Endpoint) -> bool {
    self.has_model(model) && self.has_endpoint(model, endpoint)
  }
  fn has_endpoint(&self, model: &str, endpoint: Endpoint) -> bool {
    self
      .models
      .with(|models| {
        models.get(model).and_then(|m| m.endpoints.as_ref()).map(|endpoints| {
          endpoints.contains(&endpoint) && native::supports_endpoint(self.driver.as_str(), endpoint, &self.base_url)
        })
      })
      .unwrap_or_else(|| native::supports_model_endpoint(self.driver.as_str(), model, endpoint, &self.base_url))
  }
}

struct RequestBinding<'a> {
  binding: &'a Binding,
  required: Option<&'a ProviderOrigin>,
  compatible: bool,
  media: &'a media::Requirements,
  input: &'a RequestInput,
}

impl CandidateBinding for RequestBinding<'_> {
  fn provider_id(&self) -> &ProviderId {
    self.binding.provider_id()
  }

  fn driver_id(&self) -> &DriverId {
    self.binding.driver_id()
  }

  fn has_model(&self, model: &str) -> bool {
    self.binding.has_model(model)
  }

  fn supports(&self, model: &str, endpoint: Endpoint) -> bool {
    self.matches(model, endpoint) && self.binding.supports(model, endpoint)
  }

  fn has_endpoint(&self, model: &str, endpoint: Endpoint) -> bool {
    self.matches(model, endpoint) && self.binding.has_endpoint(model, endpoint)
  }
}

impl RequestBinding<'_> {
  fn matches(&self, model: &str, endpoint: Endpoint) -> bool {
    self.compatible
      && self
        .required
        .is_none_or(|origin| origin.model == model && origin.endpoint == endpoint)
      && self.binding.models.with(|models| {
        models
          .get(model)
          .is_none_or(|capabilities| self.media.accepts(capabilities))
      })
      && (self.media.is_text_only()
        || tokn_convert::media::validate_request(
          self.input.endpoint,
          endpoint,
          self
            .required
            .and_then(|_| self.input.continuation.as_ref()?.suffix.as_ref())
            .unwrap_or(&self.input.body),
        )
        .is_ok())
  }
}

impl<T: Transport, C: Clock, E: Events> Session<T, C, E> {
  pub(super) fn resolve_route(
    &mut self,
    extracted: &RequestInterpretation,
    profile: &tokn_policy::ProfilePlan,
    route: &RoutePlan,
  ) -> Result<Resolved, Error> {
    let scoped;
    let route = if let Some(provider) = &self.input.requested_provider {
      if !route.allows_provider(provider) {
        return Err(Error::new("resolve", "provider is excluded by the route").with_kind(ErrorKind::InvalidRoute));
      }
      scoped = route.clone().with_providers(Some(BTreeSet::from([provider.clone()])));
      &scoped
    } else {
      route
    };
    media::validate_assets(&self.input.media_assets, self.observer().clock.unix_seconds())?;
    if !self.input.media_assets.is_empty() && matches!(route, RoutePlan::Relay(_)) {
      return Err(Error::new(
        "resolve",
        "provider-scoped media requires a managed account route",
      ));
    }
    if let Some(continuation) = &self.input.continuation {
      if matches!(route, RoutePlan::Relay(_)) {
        return Err(Self::continuation_error(
          "resolve",
          ContinuationError::Unsupported("native continuation requires a managed route"),
        ));
      }
      if continuation.state.is_some() && continuation.suffix.is_none() {
        return Err(Self::continuation_error(
          "resolve",
          ContinuationError::InvalidState("resuming native history requires an explicit fresh input suffix"),
        ));
      }
    }
    if profile.api_binding().is_some_and(|binding| {
      !binding
        .endpoints()
        .iter()
        .any(|operation| operation.as_str() == self.input.endpoint.as_str())
    }) {
      return Err(Error::new(
        "resolve",
        format!("profile does not expose operation '{}'", self.input.endpoint.as_str()),
      ));
    }
    self.retry = RetryPolicy::from_route(&self.state.plan, route).map_err(|error| Error::new("resolve", error))?;
    if let RoutePlan::Relay(relay) = route {
      let RelayDestination::FixedProvider(provider) = relay.destination() else {
        return Err(Error::new("resolve", "original destination requires proxy context"));
      };
      if matches!(relay.credentials(), RelayCredentials::Client) {
        if !tokn_accounts::selection::provider_allowed(provider.as_str(), self.input.allowed_providers.as_ref()) {
          return Err(Error::new("resolve", "provider access denied").with_kind(ErrorKind::ProviderAccessDenied));
        }
        if !route.allows_provider(provider) {
          return Err(Error::new("resolve", "relay provider is excluded by its policy"));
        }
        let resolved = Resolved {
          target: Target::Client,
          provider: provider.clone(),
          endpoint: self.input.endpoint,
          model: SmolStr::new(&extracted.model),
          wire_identity: WireIdentity::None,
          opaque: true,
          continuation_compatible: false,
        };
        return Ok(resolved);
      }
    }
    let pool_id = profile
      .account_pool()
      .ok_or_else(|| Error::new("resolve", "profile has no account pool"))?;
    let pool = self
      .state
      .pools
      .get(pool_id)
      .ok_or_else(|| Error::new("resolve", "missing account pool"))?;
    let required = self
      .input
      .continuation
      .as_ref()
      .and_then(|request| request.state.as_ref());
    let mut decision = self.select_continuation_route(route, pool, extracted, required.map(ProviderState::origin))?;
    let continuation_compatible = required.is_some() && matches!(decision.selection, RouteSelection::Selected { .. });
    if let Some(state) = required.filter(|_| !continuation_compatible) {
      if self
        .input
        .continuation
        .as_ref()
        .is_some_and(|request| request.policy == ContinuationPolicy::AllowRestart)
      {
        if self
          .input
          .continuation
          .as_ref()
          .is_some_and(|request| request.restart_unavailable)
        {
          return Err(Self::continuation_error(
            "resolve",
            ContinuationError::Unsupported("portable media history cannot be encoded for restart"),
          ));
        }
        state
          .validate_restart()
          .map_err(|error| Self::continuation_error("resolve", error))?;
        decision = self.select_continuation_route(route, pool, extracted, None)?;
      } else {
        return Err(Self::continuation_error(
          "resolve",
          ContinuationError::Incompatible("no compatible provider binding is available"),
        ));
      }
    }
    match decision.selection {
      RouteSelection::Selected {
        binding,
        model,
        endpoint,
      } => {
        let resolved = Resolved {
          target: Target::Account {
            binding,
            pool: pool_id.clone(),
          },
          provider: self.state.bindings[binding].provider.clone(),
          endpoint,
          model,
          wire_identity: profile.wire_identity().clone(),
          opaque: matches!(route, RoutePlan::Relay(_)),
          continuation_compatible,
        };
        Ok(resolved)
      }
      RouteSelection::NoAccount => {
        let media = media::Requirements::from_request(self.input.endpoint, &self.input.body);
        let reason = if !media.is_text_only() || !self.input.media_assets.is_empty() {
          "no eligible account satisfies this request's media capabilities, endpoint, and resource scope"
        } else {
          "no eligible account for this request"
        };
        Err(Error::new("resolve", reason).with_kind(ErrorKind::NoAccount {
          model: extracted.model.clone(),
        }))
      }
      RouteSelection::Unavailable => {
        let mut error = Error::new("resolve", "all eligible accounts are temporarily unavailable").with_kind(
          ErrorKind::AccountsUnavailable {
            retry_after: decision.retry_after,
            cause: decision.cooldown_cause,
          },
        );
        error.recoverable = true;
        Err(error)
      }
      RouteSelection::ProviderAccessDenied => {
        Err(Error::new("resolve", "provider access denied").with_kind(ErrorKind::ProviderAccessDenied))
      }
    }
  }

  fn select_continuation_route(
    &self,
    route: &RoutePlan,
    pool: &Pool,
    extracted: &RequestInterpretation,
    required: Option<&ProviderOrigin>,
  ) -> Result<RouteDecision<usize>, Error> {
    let lookup = PoolLookup {
      route,
      request: SelectionRequest {
        model: &extracted.model,
        endpoint: self.input.endpoint,
        allowed_providers: self.input.allowed_providers.as_ref(),
      },
      pool,
      session: extracted.session_id.as_deref(),
      transport_failures: &self.transport_failures,
      #[cfg(feature = "std")]
      bindings: &self.state.bindings,
    };
    let clock = &self.observer().clock;
    let members = pool.members.iter().map(|&index| (index, &self.state.bindings[index]));
    let media = media::Requirements::from_request(self.input.endpoint, &self.input.body);
    if required.is_none()
      && media.is_text_only()
      && self.input.media_assets.is_empty()
      && !members.clone().any(|(_, binding)| binding.has_known_modalities())
    {
      return lookup.select(clock, members);
    }
    let bindings: Vec<_> = members
      .map(|(index, binding)| {
        let compatible = required
          .is_none_or(|origin| binding.continuation_origin(origin.endpoint, origin.model.as_str()) == *origin)
          && self
            .input
            .media_assets
            .iter()
            .all(|asset| media::matches_asset(binding, asset));
        (
          index,
          RequestBinding {
            binding,
            required,
            compatible,
            media: &media,
            input: &self.input,
          },
        )
      })
      .collect();
    lookup.select(clock, bindings.iter().map(|(index, binding)| (*index, binding)))
  }
}

impl Binding {
  fn has_known_modalities(&self) -> bool {
    self.models.with(|models| {
      models
        .values()
        .any(|metadata| metadata.input_modalities.is_some() || metadata.output_modalities.is_some())
    })
  }
}

struct PoolLookup<'a> {
  route: &'a RoutePlan,
  request: SelectionRequest<'a>,
  pool: &'a Pool,
  session: Option<&'a str>,
  transport_failures: &'a BTreeSet<usize>,
  #[cfg(feature = "std")]
  bindings: &'a [Binding],
}

impl PoolLookup<'_> {
  fn select<'a, B: CandidateBinding + 'a>(
    &self,
    clock: &impl Clock,
    bindings: impl Iterator<Item = (usize, &'a B)> + Clone,
  ) -> Result<RouteDecision<usize>, Error> {
    // Keep the full pool visible to discovery, even on a transport retry.
    // Only the ranked bindings are filtered, and only for the first pass.
    let select = |avoid: &BTreeSet<usize>| {
      let untried = |mut ranks: BTreeMap<usize, i32>| {
        if !avoid.is_empty() {
          ranks.retain(|index, _| !avoid.contains(index));
        }
        ranks
      };
      #[cfg(feature = "std")]
      if let Some(runtime) = self.pool.standard.with(|pool| pool.clone()) {
        return decide_route(
          self.route,
          self.request,
          bindings.clone(),
          std::time::Instant::now,
          |ranks| self.acquire_linked(&runtime, untried(ranks)),
        );
      }
      let now = clock.now();
      decide_route(
        self.route,
        self.request,
        bindings.clone(),
        || clock.now(),
        |ranks| {
          let ranks = untried(ranks);
          self.pool.state.with(|pool| pool.select(now, self.session, &ranks))
        },
      )
    };
    let invalid = |error| Error::new("resolve", error).with_kind(ErrorKind::InvalidRoute);
    let decision = select(self.transport_failures).map_err(invalid)?;
    if decision.selection == RouteSelection::Unavailable && !self.transport_failures.is_empty() {
      // Reuse a previously tried binding when no healthy alternative exists.
      return select(&BTreeSet::new()).map_err(invalid);
    }
    Ok(decision)
  }

  #[cfg(feature = "std")]
  fn acquire_linked(
    &self,
    runtime: &tokn_accounts::link::AccountPoolRuntime,
    ranks: BTreeMap<usize, i32>,
  ) -> tokn_accounts::pool_state::Selection<usize, std::time::Instant> {
    use tokn_accounts::{link::ProviderBindingKey, pool_state::Selection};
    let keyed = ranks
      .iter()
      .map(|(&index, &rank)| {
        let binding = &self.bindings[index];
        (
          ProviderBindingKey::new(binding.provider.clone(), binding.account.id.as_str()),
          rank,
        )
      })
      .collect();
    Selection::from(runtime.acquire_ranks(self.session, &keyed)).map(|selected| {
      // The runtime can only return a key from the supplied ranks. Account
      // input order may differ from binding indexes when accounts are disabled.
      ranks
        .keys()
        .copied()
        .find(|&index| {
          let binding = &self.bindings[index];
          &binding.provider == selected.provider_id() && binding.account.id == selected.account_id()
        })
        .expect("pool selected a ranked binding")
    })
  }
}
