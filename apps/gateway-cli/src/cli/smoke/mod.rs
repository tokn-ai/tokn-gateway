use super::OutputFormat;
use crate::cli::config_context;
use anyhow::Result;
use clap::Subcommand;
use std::path::{Path, PathBuf};
use tokn_gateway::runtime::RuntimeConfig;

mod model;
mod provider;
mod send;

pub use model::ModelArgs;
pub use provider::ProviderArgs;
pub use send::SendArgs;

#[derive(Subcommand, Debug)]
pub enum SmokeCmd {
  /// Send a request through a configured LLM API listener.
  Send(SendArgs),
  /// Show providers that support a model.
  Model(ModelArgs),
  /// Show configuration, driver metadata, and models for a provider.
  Provider(ProviderArgs),
}

pub async fn run_cmd(cfg_path: Option<PathBuf>, cmd: SmokeCmd) -> Result<()> {
  match cmd {
    SmokeCmd::Send(args) => send::run(cfg_path, args).await,
    SmokeCmd::Model(args) => model::run(args).await,
    SmokeCmd::Provider(args) => provider::run(cfg_path, args).await,
  }
}

fn load_runtime(explicit: Option<&Path>) -> Result<RuntimeConfig> {
  let path = tokn_config::resolve_config_path(explicit)?;
  let compiled = tokn_config::v2::load_config(&path)?;
  let accounts = tokn_auth::AuthStore::load(None, None)?.accounts;
  let runtime = RuntimeConfig { compiled, accounts };
  config_context::log_warnings(&path, &runtime);
  Ok(runtime)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn native_config_warns_only_about_ignored_destinations_of_enabled_providers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(
      &path,
      r#"
schema_version = 2
[providers.deepseek]
enable = false
[providers.custom]
driver = "openai"
base_url = "https://backend.invalid/v1/"
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
"#,
    )
    .unwrap();
    let compiled = tokn_config::v2::load_config(&path).unwrap();
    let accounts = [
      ("openai", "http://127.0.0.1:8080/v1"),
      ("deepseek", "https://other.invalid"),
      ("custom", "https://backend.invalid/v1"),
    ]
    .map(|(provider, url)| {
      toml::from_str(&format!("id='{provider}'\nprovider='{provider}'\nbase_url='{url}'\n")).unwrap()
    });
    let effective = RuntimeConfig {
      compiled,
      accounts: accounts.into(),
    };
    assert_eq!(
      config_context::config_warnings(&effective),
      [tokn_config::v2::ConfigWarning::AccountBaseUrlIgnored {
        provider: "openai".into(),
        count: 1,
      }]
    );
    assert_eq!(
      effective.accounts[0].base_url.as_deref(),
      Some("http://127.0.0.1:8080/v1")
    );
    assert_eq!(effective.compiled.gateway().providers()["openai"].base_url(), None);
  }

  #[test]
  fn smoke_rejects_unversioned_config() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, "[server]\nport = 4242\n").unwrap();
    let error = load_runtime(Some(&path)).err().unwrap();
    assert!(error.to_string().contains("schema_version = 2"));
  }
}
