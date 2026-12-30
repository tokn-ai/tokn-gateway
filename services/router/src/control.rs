//! Keep the browser controls separate from model authentication, CORS,
//! and request recording, including on wildcard API listeners.
#[cfg(test)]
mod tests;

use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use std::net::SocketAddr;

pub(crate) fn guard(routes: Router) -> Router {
  routes.route_layer(middleware::from_fn(local_only))
}

fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
  let mut values = headers.get_all(name).iter();
  let value = values.next()?.to_str().ok()?;
  values.next().is_none().then_some(value)
}

fn local_request(request: &Request) -> bool {
  let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>() else {
    return false;
  };
  let Some(local) = request.extensions().get::<SocketAddr>() else {
    return false;
  };
  if !peer.ip().to_canonical().is_loopback() || !local.ip().to_canonical().is_loopback() {
    return false;
  }
  let headers = request.headers();
  let Some(host) = single(headers, "host") else {
    return false;
  };
  // Pin the browser origin to a literal local address or localhost on the
  // actual listener port. Never infer locality from forwarded headers.
  let port = if local.port() == 80 {
    String::new()
  } else {
    format!(":{}", local.port())
  };
  let ip = local.ip().to_canonical();
  let literal = if ip.is_ipv6() {
    format!("[{ip}]{port}")
  } else {
    format!("{ip}{port}")
  };
  if host != literal && !host.eq_ignore_ascii_case(&format!("localhost{port}")) {
    return false;
  }
  if request.uri().authority().is_some()
    || headers.contains_key("forwarded")
    || headers.keys().any(|key| key.as_str().starts_with("x-forwarded-"))
  {
    return false;
  }
  if headers.contains_key(header::ORIGIN) && single(headers, "origin") != Some(format!("http://{host}").as_str()) {
    return false;
  }
  !headers.contains_key("sec-fetch-site") || matches!(single(headers, "sec-fetch-site"), Some("same-origin" | "none"))
}

async fn local_only(request: Request, next: Next) -> Response {
  if !local_request(&request) {
    return StatusCode::NOT_FOUND.into_response();
  }
  if !matches!(*request.method(), Method::GET | Method::HEAD)
    && (single(request.headers(), "x-tokn-admin") != Some("control") || !request.headers().contains_key(header::ORIGIN))
  {
    return StatusCode::FORBIDDEN.into_response();
  }
  let mut response = next.run(request).await;
  let headers = response.headers_mut();
  headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
  headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
  ));
  headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
  headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
  headers.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
  response
}
