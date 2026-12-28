//! Pure relay header policy shared by standard and injected sessions.

use alloc::collections::BTreeSet;
use tokn_core::headers::HeaderMap;

// Client-credential relays retain Connection and Keep-Alive for replay.
// Switch mode removes them along with all nominated connection fields.
const HOP_BY_HOP: &[&str] = &[
  "host",
  "proxy-authorization",
  "proxy-connection",
  "te",
  "trailer",
  "transfer-encoding",
  "upgrade",
];

pub(crate) fn passthrough_headers(inbound: &HeaderMap, preserve_host: bool, preserve_client_auth: bool) -> HeaderMap {
  // Switch keeps end-to-end headers, but the caller's credentials and
  // connection-specific fields must never accompany an account's token.
  let mut connection_fields = BTreeSet::new();
  if !preserve_client_auth {
    for value in inbound.get_all("connection").chain(inbound.get_all("proxy-connection")) {
      for name in value.as_str().split(',') {
        connection_fields.insert(name.trim().to_ascii_lowercase());
      }
    }
  }
  let mut headers = HeaderMap::new();
  for (name, value) in inbound.iter() {
    let lower = name.as_str();
    if lower.starts_with("x-tokn-router-") || matches!(lower, "x-route-mode" | "x-behave-as") {
      continue;
    }
    if !preserve_client_auth && (switch_excludes(lower) || connection_fields.contains(lower)) {
      continue;
    }
    if HOP_BY_HOP.contains(&lower) && !(preserve_host && lower == "host") {
      continue;
    }
    if preserve_client_auth {
      headers.insert(name.clone(), value.clone());
    } else {
      headers.append(name.clone(), value.clone());
    }
  }
  headers
}

fn switch_excludes(name: &str) -> bool {
  matches!(
    name,
    "authorization"
      | "api-key"
      | "x-api-key"
      | "x-goog-api-key"
      | "x-zcode-authorization"
      | "chatgpt-account-id"
      | "openai-organization"
      | "openai-project"
      | "cookie"
      | "connection"
      | "keep-alive"
      | "proxy-authenticate"
  )
}

pub(crate) const BODY_DIGEST_HEADERS: &[&str] = &["content-md5", "digest", "content-digest", "repr-digest"];

/// Body digests cease to describe a transformed request payload.
pub(crate) fn remove_body_digests(headers: &mut HeaderMap) {
  for name in BODY_DIGEST_HEADERS {
    headers.remove(*name);
  }
}
