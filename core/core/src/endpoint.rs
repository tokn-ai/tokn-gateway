use crate::types::SmolStr;
use serde::Serialize;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Endpoint {
  ChatCompletions,
  Responses,
  Messages,
}

impl Endpoint {
  pub fn as_str(self) -> &'static str {
    match self {
      Endpoint::ChatCompletions => "chat_completions",
      Endpoint::Responses => "responses",
      Endpoint::Messages => "messages",
    }
  }

  /// Best-effort guess at which [`Endpoint`] variant a given path
  /// represents. Used only to populate [`tokn_requests::RawInbound::endpoint`];
  /// the proxy passthrough pipeline never branches on it.
  pub fn infer_from(path: impl AsRef<str>) -> Option<Self> {
    let path = path.as_ref();
    if path.ends_with("/chat/completions") {
      Some(Endpoint::ChatCompletions)
    } else if path.ends_with("/responses") {
      Some(Endpoint::Responses)
    } else if path.ends_with("/messages") {
      Some(Endpoint::Messages)
    } else {
      None
    }
  }
}

impl core::fmt::Display for Endpoint {
  fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
    f.write_str(self.as_str())
  }
}

// Monitor labels include operations forwarded by the proxy. Recognizing a
// path here does not make it a native generation endpoint.
const MONITOR_OPERATIONS: &[(&str, &str)] = &[
  ("chat_completions", "chat/completions"),
  ("messages", "messages"),
  ("responses", "responses"),
  ("responses_compact", "responses/compact"),
  ("images_edits", "images/edits"),
  ("images_generations", "images/generations"),
  ("images_variations", "images/variations"),
];

pub const TRANSCRIPTION_PATH: &str = "/backend-api/transcribe";
pub const WEB_PATH: &str = "/backend-api/codex/alpha/search";
pub const APPROVAL_MODEL: &str = "codex-auto-review";

/// A review uses the ordinary Responses transport. Mentions of approvals in
/// conversation history or tool definitions do not identify a review.
pub fn is_approval_request(endpoint: &str, model: &str) -> bool {
  model == APPROVAL_MODEL && llm_path_hint(endpoint) == Some("responses")
}

/// Query, open, click and find are actions on the same inbound Web request.
pub fn is_web_request(value: &str) -> bool {
  value == "web" || has_exact_path(value, WEB_PATH)
}

/// Codex sends multipart audio without a model. Only this exact endpoint
/// can identify it before routing, never a suffix or a query parameter.
pub fn is_transcription(value: &str) -> bool {
  value == "transcription" || has_exact_path(value, TRANSCRIPTION_PATH)
}

fn has_exact_path(value: &str, path: &str) -> bool {
  let target = value.split(['?', '#']).next().unwrap_or_default();
  let Some(prefix) = target.strip_suffix(path) else {
    return false;
  };
  prefix.is_empty()
    || prefix.split_once("://").is_some_and(|(scheme, host)| {
      (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !host.is_empty()
        && !host.contains('/')
    })
}

/// Safe label for request monitors. Typed operations and usage identify an
/// LLM request even if it failed before a model or provider was selected.
pub fn llm_operation(
  endpoint: Option<&str>,
  usage_kind: Option<&str>,
  has_route_identity: bool,
  inbound_url: Option<&str>,
  outbound_url: Option<&str>,
) -> Option<&'static str> {
  let known_operation = |label: &str| {
    if label.eq_ignore_ascii_case("chat") {
      return Some("chat_completions");
    }
    MONITOR_OPERATIONS
      .iter()
      .find_map(|&(known, _)| label.eq_ignore_ascii_case(known).then_some(known))
  };
  if let Some(operation) = endpoint.and_then(known_operation) {
    return Some(operation);
  }
  // These are client operations. An upstream rewrite on its own
  // must not reclassify a different inbound request.
  if endpoint.is_some_and(is_transcription) || inbound_url.is_some_and(is_transcription) {
    return Some("transcription");
  }
  if endpoint.is_some_and(is_web_request) || inbound_url.is_some_and(is_web_request) {
    return Some("web");
  }
  // Image endpoints share the Responses usage shape. A known route tells
  // us the operation, whereas the token counters only identify a format.
  if has_route_identity {
    if let Some(operation) = [endpoint, inbound_url, outbound_url]
      .into_iter()
      .flatten()
      .find_map(llm_path_hint)
    {
      return Some(operation);
    }
  }
  usage_kind.and_then(known_operation)
}

/// Retain a suffix shared by inbound and upstream URLs until route identity
/// is known. Check Codex transcription and Web on the inbound path only.
pub fn llm_path_hint(url: &str) -> Option<&'static str> {
  let target = url.split(['?', '#']).next()?;
  let path = match target.split_once("://") {
    Some((_, authority)) => authority.split_once('/')?.1,
    None => target,
  };
  let path = path.trim_end_matches('/');
  MONITOR_OPERATIONS.iter().find_map(|&(operation, suffix)| {
    let (prefix, tail) = path.split_at_checked(path.len().checked_sub(suffix.len())?)?;
    ((prefix.is_empty() || prefix.ends_with('/')) && tail.eq_ignore_ascii_case(suffix)).then_some(operation)
  })
}

/// The requested operation or an opaque path retained by a passthrough request.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(untagged)]
pub enum RequestEndpoint {
  Known(Endpoint),
  CustomPath(SmolStr),
}

impl RequestEndpoint {
  pub fn as_str(&self) -> &str {
    match self {
      RequestEndpoint::Known(endpoint) => endpoint.as_str(),
      RequestEndpoint::CustomPath(label) => label.as_str(),
    }
  }

  pub fn custom(label: impl Into<SmolStr>) -> Self {
    Self::CustomPath(label.into())
  }

  pub fn infer_from_path(path: impl AsRef<str>) -> Self {
    let path = path.as_ref();
    if let Some(endpoint) = Endpoint::infer_from(path) {
      Self::Known(endpoint)
    } else {
      Self::CustomPath(SmolStr::new(path))
    }
  }

  pub fn resolved(&self) -> Option<Endpoint> {
    match self {
      RequestEndpoint::Known(endpoint) => Some(*endpoint),
      RequestEndpoint::CustomPath(_) => None,
    }
  }
}

impl From<Endpoint> for RequestEndpoint {
  fn from(value: Endpoint) -> Self {
    Self::Known(value)
  }
}

impl PartialEq<Endpoint> for RequestEndpoint {
  fn eq(&self, other: &Endpoint) -> bool {
    match self {
      RequestEndpoint::Known(endpoint) => endpoint == other,
      RequestEndpoint::CustomPath(_) => false,
    }
  }
}

impl core::fmt::Display for RequestEndpoint {
  fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
    f.write_str(self.as_str())
  }
}

/// Per-provider declarative rule mapping a model id glob pattern to the
/// set of endpoints that model is allowed to be served on.
///
/// Patterns use a tiny `*`-only glob (no character classes, no `?`).
/// Examples: `"claude-*"`, `"gpt-5*"`, `"o4-mini"`.
///
/// Lives in `tokn-core` so both [`ProviderInfo`] and the descriptor type
/// in `tokn-auth` can reference it without a dependency cycle.
#[derive(Copy, Clone, Debug)]
pub struct EndpointRule {
  pub pattern: &'static str,
  pub endpoints: &'static [Endpoint],
}

/// Walk `rules` in order; the first pattern that matches `model` wins.
/// Returns `Some(true)` if that rule allows `endpoint`, `Some(false)` if
/// it explicitly does not, and `None` if no rule matched.
pub fn match_endpoint_rule(rules: &[EndpointRule], model: &str, endpoint: Endpoint) -> Option<bool> {
  for rule in rules {
    if glob_match(rule.pattern, model) {
      return Some(rule.endpoints.contains(&endpoint));
    }
  }
  None
}

/// Tiny `*`-only glob matcher. `*` matches any (possibly empty) run of
/// characters; everything else matches literally. ASCII case-sensitive.
pub fn glob_match(pattern: &str, input: &str) -> bool {
  let p = pattern.as_bytes();
  let s = input.as_bytes();
  fn rec(p: &[u8], s: &[u8]) -> bool {
    let mut pi = 0;
    let mut si = 0;
    while pi < p.len() {
      if p[pi] == b'*' {
        // Collapse consecutive '*'.
        while pi < p.len() && p[pi] == b'*' {
          pi += 1;
        }
        if pi == p.len() {
          return true;
        }
        let rest = &p[pi..];
        while si <= s.len() {
          if rec(rest, &s[si..]) {
            return true;
          }
          si += 1;
        }
        return false;
      } else {
        if si >= s.len() || p[pi] != s[si] {
          return false;
        }
        pi += 1;
        si += 1;
      }
    }
    si == s.len()
  }
  rec(p, s)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn approval_requires_the_review_model_on_responses() {
    for endpoint in [
      "responses",
      "/v1/responses",
      "https://example.test/backend-api/codex/responses?stream=true",
    ] {
      assert!(is_approval_request(endpoint, APPROVAL_MODEL));
      assert!(!is_approval_request(endpoint, "codex-auto-review-preview"));
    }
    for endpoint in ["messages", "responses_compact", "/other?next=/responses", WEB_PATH] {
      assert!(!is_approval_request(endpoint, APPROVAL_MODEL));
    }
  }

  #[test]
  fn web_uses_only_the_exact_inbound_path_or_safe_label() {
    for value in [
      "web",
      WEB_PATH,
      "https://example.test/backend-api/codex/alpha/search?q=private#result",
    ] {
      assert_eq!(llm_operation(Some(value), None, false, None, None), Some("web"));
      assert_eq!(llm_operation(None, None, false, Some(value), None), Some("web"));
      assert_eq!(llm_operation(None, None, true, None, Some(value)), None);
    }
    for value in [
      "/web",
      "/other/backend-api/codex/alpha/search",
      "/backend-api/codex/alpha/search/",
      "/other?q=/backend-api/codex/alpha/search",
    ] {
      assert!(!is_web_request(value));
    }
    assert_eq!(llm_operation(None, Some("web"), true, None, None), None);
    assert_eq!(Endpoint::infer_from(WEB_PATH), None);
  }

  #[test]
  fn codex_transcription_requires_the_exact_path_but_no_model_or_usage() {
    for path in [
      "transcription",
      TRANSCRIPTION_PATH,
      "/backend-api/transcribe?key=secret",
      "https://example.test/backend-api/transcribe#fragment",
      "http://example.test/backend-api/transcribe",
    ] {
      assert!(is_transcription(path));
      for routed in [false, true] {
        assert_eq!(
          llm_operation(Some(path), None, routed, None, None),
          Some("transcription")
        );
        assert_eq!(
          llm_operation(None, None, routed, Some(path), None),
          Some("transcription")
        );
        assert_eq!(llm_operation(None, None, routed, None, Some(path)), None);
      }
    }
    assert_eq!(llm_operation(None, Some("transcription"), true, None, None), None);
    for path in [
      "/transcribe",
      "/backend-api/transcribe/",
      "/backend-api/transcribe/results",
      "/backend-api/Transcribe",
      "/transcription",
      "backend-api/transcribe",
      "/other/backend-api/transcribe",
      "https://example.test/prefix/backend-api/transcribe",
      "https:///backend-api/transcribe",
      "/status?next=/backend-api/transcribe",
      "/v1/audio/transcriptions",
      "/backend-api/codex/realtime/calls",
    ] {
      assert!(!is_transcription(path), "{path}");
      assert_eq!(
        llm_operation(Some(path), None, true, Some(path), Some(path)),
        None,
        "{path}"
      );
    }
    assert_eq!(Endpoint::infer_from(TRANSCRIPTION_PATH), None);
  }

  #[test]
  fn routed_image_paths_win_over_usage_shape_but_not_typed_endpoints() {
    let path = "/backend-api/codex/images/edits";
    let usage = Some("responses");
    for (endpoint, inbound, outbound) in [
      (Some(path), None, None),
      (None, Some(path), None),
      (None, None, Some(path)),
    ] {
      assert_eq!(
        llm_operation(endpoint, usage, true, inbound, outbound),
        Some("images_edits")
      );
      assert_eq!(
        llm_operation(endpoint, usage, false, inbound, outbound),
        Some("responses")
      );
    }
    assert_eq!(
      llm_operation(Some("messages"), usage, true, Some(path), None),
      Some("messages")
    );
  }

  #[test]
  fn llm_labels_use_safe_operation_names_and_require_identity_for_paths() {
    assert_eq!(
      llm_operation(Some("messages"), None, false, None, None),
      Some("messages")
    );
    assert_eq!(
      llm_operation(None, Some("CHAT"), false, None, None),
      Some("chat_completions")
    );
    for (path, operation) in [
      ("/private/CHAT/completions/", "chat_completions"),
      ("/private/messages?key=private", "messages"),
      ("/private/responses#private", "responses"),
      ("/private/responses/compact/?key=private", "responses_compact"),
      ("/private/IMAGES/edits/?key=private", "images_edits"),
      ("https://example.test/v1/images/generations", "images_generations"),
      ("/v1/images/variations#private", "images_variations"),
    ] {
      assert_eq!(llm_operation(Some(operation), None, false, None, None), Some(operation));
      assert_eq!(llm_operation(Some(path), None, false, Some(path), Some(path)), None);
      assert_eq!(llm_operation(Some(path), None, true, None, None), Some(operation));
      assert_eq!(llm_operation(None, None, true, Some(path), None), Some(operation));
      assert_eq!(llm_operation(None, None, true, None, Some(path)), Some(operation));
    }
    for path in [
      "/models?next=/responses",
      "/events#/messages",
      "/v1/completions",
      "/other-messages",
      "/responses/item",
      "/images/edits/123",
      "/other-images/generations",
      "/images?next=/images/variations",
      "https://images/edits",
      "/éimages/edits",
    ] {
      assert_eq!(llm_operation(None, None, true, Some(path), None), None);
    }
    assert_eq!(Endpoint::infer_from("/private/responses/compact"), None);
    assert_eq!(Endpoint::infer_from("/v1/images/edits"), None);
  }
}
