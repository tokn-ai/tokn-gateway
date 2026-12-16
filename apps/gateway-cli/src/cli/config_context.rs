use std::path::Path;

pub use tokn_accounts::context::{AccountView, ConfigContext, ResolvedProviderAuth};
use tokn_config::v2::{account_destination_warnings, ConfigWarning};
use tokn_gateway::runtime::RuntimeConfig;

pub(super) fn config_warnings(runtime: &RuntimeConfig) -> Vec<ConfigWarning> {
  account_destination_warnings(&runtime.accounts, |name| {
    let (id, provider) = runtime.compiled.gateway().providers().get_key_value(name)?;
    provider
      .base_url()
      .or_else(|| tokn_accounts::native::provider_default_base_url(id, provider.driver()))
  })
}

pub(super) fn log_warnings(path: &Path, runtime: &RuntimeConfig) {
  for warning in config_warnings(runtime) {
    tracing::warn!(config = %path.display(), warning = %warning, "gateway configuration warning");
  }
}
