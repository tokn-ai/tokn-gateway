//! A transport snapshot independent of whether execution is local or remote.

use crate::frontend::{LiveProxyIngress, ProxyIngress};
use crate::v2::{ForwardProxyState, InboundConnectionInfo, LiveForwardProxyState, ProxyAuthenticationError};
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::response::Response;
use std::sync::Arc;
use tokn_access::AccessContext;
use tokn_policy::{ClientAuthPlan, ConnectAction, ForwardProxyListenerPlan, IngressAuthority};

#[derive(Clone)]
pub(crate) enum IngressSource {
  Local(LiveForwardProxyState),
  Remote(LiveProxyIngress),
}

impl From<LiveForwardProxyState> for IngressSource {
  fn from(state: LiveForwardProxyState) -> Self {
    Self::Local(state)
  }
}

impl IngressSource {
  pub(crate) fn current(&self) -> IngressState {
    match self {
      Self::Local(state) => IngressState::Local(state.current()),
      Self::Remote(state) => IngressState::Remote(state.current()),
    }
  }
}

pub(crate) enum IngressState {
  Local(Arc<ForwardProxyState>),
  Remote(Arc<ProxyIngress>),
}

impl IngressState {
  pub(crate) fn events(&self) -> Arc<tokn_core::event::EventBus> {
    match self {
      Self::Local(state) => state.events.clone(),
      Self::Remote(state) => state.events.clone(),
    }
  }

  pub(crate) fn connect_action_for(&self, ingress: &IngressAuthority) -> ConnectAction {
    match self {
      Self::Local(state) => state.connect_action_for(ingress),
      Self::Remote(state) => state.connect_action_for(ingress),
    }
  }

  pub(crate) fn pinned_tls_config(&self, ingress: &IngressAuthority) -> anyhow::Result<Arc<rustls::ServerConfig>> {
    match self {
      Self::Local(state) => state.pinned_tls_config(ingress),
      Self::Remote(state) => state.pinned_tls_config(ingress),
    }
  }

  pub(crate) async fn authenticate_proxy(
    &self,
    headers: &mut HeaderMap,
  ) -> Result<AccessContext, ProxyAuthenticationError> {
    match self {
      Self::Local(state) => state.authenticate_proxy(headers).await,
      Self::Remote(state) => authenticate_proxy(state.listener.client_auth(), state.access.clone(), headers).await,
    }
  }

  pub(crate) async fn dispatch_http(
    &self,
    ingress: &IngressAuthority,
    scheme: &'static str,
    access: AccessContext,
    connection: InboundConnectionInfo,
    request: Request,
  ) -> Response {
    match self {
      Self::Local(state) => state.dispatch_http(ingress, scheme, access, connection, request).await,
      Self::Remote(state) => state.dispatch_http(ingress, scheme, access, connection, request).await,
    }
  }
}

// V2 never interprets a Basic username as a routing override. Both schemes
// supply the same local key to AccessStore, including its provider restrictions.
fn proxy_token(value: &str) -> Option<String> {
  let mut parts = value.split_ascii_whitespace();
  let scheme = parts.next()?;
  let credentials = parts.next()?;
  if parts.next().is_some() {
    return None;
  }
  if scheme.eq_ignore_ascii_case("bearer") {
    return Some(credentials.to_owned());
  }
  if !scheme.eq_ignore_ascii_case("basic") {
    return None;
  }
  let decoded = super::base64_decode(credentials)?;
  let key = decoded.strip_prefix(b"tokn:")?;
  if key.is_empty() || !key.iter().all(u8::is_ascii_graphic) || key.contains(&b':') {
    return None;
  }
  Some(std::str::from_utf8(key).ok()?.to_owned())
}

pub(crate) async fn authenticate_proxy(
  client_auth: ClientAuthPlan,
  access: Arc<tokn_access::AccessStore>,
  headers: &mut HeaderMap,
) -> Result<AccessContext, ProxyAuthenticationError> {
  use axum::http::header::PROXY_AUTHORIZATION;

  let mut values = headers.get_all(PROXY_AUTHORIZATION).iter();
  let authorization = match (client_auth, values.next(), values.next()) {
    (ClientAuthPlan::LocalKeys, Some(value), None) => value.to_str().ok().and_then(proxy_token),
    _ => None,
  };
  headers.remove(PROXY_AUTHORIZATION);
  if client_auth == ClientAuthPlan::None {
    return Ok(AccessContext::unrestricted());
  }
  let token = authorization.ok_or(ProxyAuthenticationError::Rejected)?;
  tokio::task::spawn_blocking(move || access.authenticate(Some(&token)))
    .await
    .map_err(|error| {
      tracing::error!(%error, "v2 proxy authentication task failed");
      ProxyAuthenticationError::Unavailable
    })?
    .map_err(|_| ProxyAuthenticationError::Rejected)
}

pub(crate) fn connect_action_for(listener: &ForwardProxyListenerPlan, ingress: &IngressAuthority) -> ConnectAction {
  listener
    .connect_rules()
    .iter()
    .find(|rule| {
      let matcher = rule.matcher();
      (matcher.hosts().is_empty() || matcher.hosts().iter().any(|pattern| pattern.matches(ingress.host())))
        && (matcher.ports().is_empty() || matcher.ports().contains(&ingress.port()))
    })
    .map(|rule| rule.action())
    .unwrap_or_else(|| listener.default_connect_action())
}

#[cfg(test)]
mod tests {
  use super::*;
  use axum::http::header::{AUTHORIZATION, PROXY_AUTHORIZATION};
  use base64::Engine;

  #[tokio::test]
  async fn basic_uses_local_keys_and_preserves_origin_authentication() {
    let access = Arc::new(tokn_access::AccessStore::disabled());
    let key = access.create_key("client", vec!["openai".into()]).unwrap();
    let basic = |value: &str| format!("bAsIc {}", base64::engine::general_purpose::STANDARD.encode(value));
    let valid = basic(&format!("tokn:{}", key.token));
    let bearer = format!("Bearer {}", key.token);
    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, "Bearer origin".parse().unwrap());
    for credential in [&valid, &bearer] {
      headers.insert(PROXY_AUTHORIZATION, credential.parse().unwrap());
      let context = authenticate_proxy(ClientAuthPlan::LocalKeys, access.clone(), &mut headers)
        .await
        .unwrap();
      assert_eq!(context.key_id.as_ref(), Some(&key.id));
      assert_eq!(context.providers, key.providers);
      assert_eq!(headers[AUTHORIZATION], "Bearer origin");
      assert!(!headers.contains_key(PROXY_AUTHORIZATION));
    }

    for invalid in [
      basic(&format!("switch:{}", key.token)),
      basic(&format!("tokn:{}\n", key.token)),
      basic("tokn:"),
      basic("tokn:unknown"),
      basic("tokn"),
      format!("{valid} extra"),
      "Basic $$$".into(),
    ] {
      headers.insert(PROXY_AUTHORIZATION, invalid.parse().unwrap());
      assert!(matches!(
        authenticate_proxy(ClientAuthPlan::LocalKeys, access.clone(), &mut headers).await,
        Err(ProxyAuthenticationError::Rejected)
      ));
    }
    headers.append(PROXY_AUTHORIZATION, valid.parse().unwrap());
    headers.append(PROXY_AUTHORIZATION, bearer.parse().unwrap());
    assert!(matches!(
      authenticate_proxy(ClientAuthPlan::LocalKeys, access.clone(), &mut headers).await,
      Err(ProxyAuthenticationError::Rejected)
    ));
    assert!(!headers.contains_key(PROXY_AUTHORIZATION));

    access.revoke_key(&key.id).unwrap();
    headers.insert(PROXY_AUTHORIZATION, valid.parse().unwrap());
    assert!(matches!(
      authenticate_proxy(ClientAuthPlan::LocalKeys, access, &mut headers).await,
      Err(ProxyAuthenticationError::Rejected)
    ));
  }
}
