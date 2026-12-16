use std::collections::BTreeMap;
use tokn_core::account::AccountConfig;
use tokn_core::upstream_url::{CanonicalUpstreamUrl, CleartextHttpPolicy};

/// A non-fatal diagnostic from preparing a native v2 configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigWarning {
  /// An enabled account carries a different destination from its v2 provider.
  AccountBaseUrlIgnored { provider: String, count: usize },
}

impl std::fmt::Display for ConfigWarning {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::AccountBaseUrlIgnored { provider, count } => write!(
        formatter,
        "native v2 ignores conflicting account base_url settings for provider `{provider}` ({count} affected). Set base_url in [providers.{provider}] to change the destination"
      ),
    }
  }
}

/// Compare enabled account hints with the effective v2 provider destinations.
/// A missing destination represents a disabled or unknown provider. Diagnostics
/// contain neither URL values nor account credentials.
pub fn account_destination_warnings<'a>(
  accounts: &[AccountConfig],
  destination: impl Fn(&str) -> Option<&'a str>,
) -> Vec<ConfigWarning> {
  let mut conflicts = BTreeMap::new();
  for account in accounts.iter().filter(|account| account.enabled) {
    let Some(hint) = account.base_url.as_deref() else {
      continue;
    };
    let Some(effective) = destination(&account.provider) else {
      continue;
    };
    // Compare canonical prefixes only. An invalid hint cannot override a
    // valid provider, and parsing it here never authorizes a connection.
    let canonical = |raw: &str| CanonicalUpstreamUrl::parse(raw, CleartextHttpPolicy::Allow);
    if !matches!((canonical(hint), canonical(effective)), (Ok(a), Ok(b)) if a == b) {
      *conflicts.entry(account.provider.as_str()).or_insert(0) += 1;
    }
  }
  conflicts
    .into_iter()
    .map(|(provider, count)| ConfigWarning::AccountBaseUrlIgnored {
      provider: provider.to_owned(),
      count,
    })
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn account(id: &str, provider: &str, base_url: Option<&str>) -> AccountConfig {
    let mut account: AccountConfig =
      toml::from_str(&format!("id = {id:?}\nprovider = {provider:?}\nenabled = true\n")).unwrap();
    account.base_url = base_url.map(str::to_string);
    account
  }

  #[test]
  fn destination_warnings_aggregate_only_live_conflicts_without_url_values() {
    let mut disabled = account("disabled", "one", Some("https://old.invalid"));
    disabled.enabled = false;
    let accounts = [
      disabled,
      account("empty", "one", None),
      account("same", "one", Some("https://backend.invalid/v1")),
      account("different", "one", Some("https://private.invalid/v1")),
      account("invalid", "one", Some("https://secret@private.invalid")),
      account("omitted", "two", Some("https://old.invalid")),
    ];
    let warnings = account_destination_warnings(&accounts, |id| (id == "one").then_some("https://backend.invalid/v1/"));
    assert_eq!(
      warnings,
      [ConfigWarning::AccountBaseUrlIgnored {
        provider: "one".into(),
        count: 2
      }]
    );
    let text = warnings[0].to_string();
    assert!(text.contains("[providers.one]"));
    assert!(!text.contains("secret"));
    assert!(!text.contains("invalid"));
  }
}
