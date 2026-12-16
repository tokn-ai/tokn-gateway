use super::OutputFormat;
use crate::cli::config_context::{compile_effective_v2_config, EffectiveV2Config};
use anyhow::Result;
use clap::Subcommand;
use std::path::{Path, PathBuf};
use tokn_router_legacy_config::v2::V2ProjectionOptions;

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

fn load_effective_v2_config(explicit: Option<&Path>) -> Result<EffectiveV2Config> {
  let config = tokn_config::load_config(explicit)?;
  let accounts = crate::server_runtime::load_accounts(Some(config.path()))?;
  let effective = compile_effective_v2_config(config, accounts, V2ProjectionOptions::default())?;
  effective.log_warnings();
  Ok(effective)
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
    let config = tokn_config::load_config(Some(&path)).unwrap();
    let accounts = [
      ("openai", "http://127.0.0.1:8080/v1"),
      ("deepseek", "https://other.invalid"),
      ("custom", "https://backend.invalid/v1"),
    ]
    .map(|(provider, url)| {
      toml::from_str(&format!("id='{provider}'\nprovider='{provider}'\nbase_url='{url}'\n")).unwrap()
    });
    let effective = compile_effective_v2_config(config, accounts.into(), V2ProjectionOptions::default()).unwrap();
    assert_eq!(
      effective.warnings,
      [
        tokn_router_legacy_config::v2::V2ProjectionWarning::AccountBaseUrlIgnored {
          provider: "openai".into(),
          count: 1,
        }
      ]
    );
    assert_eq!(
      effective.accounts[0].base_url.as_deref(),
      Some("http://127.0.0.1:8080/v1")
    );
    assert_eq!(effective.compiled.gateway().providers()["openai"].base_url(), None);
  }

  #[test]
  fn legacy_config_is_projected_instead_of_entering_the_strict_v2_loader() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, "[server]\nport = 4242\n").unwrap();
    let config = tokn_config::load_config(Some(&path)).unwrap();
    let account = toml::from_str(
      r#"id = "primary"
provider = "github-copilot"
enabled = true
"#,
    )
    .unwrap();

    let effective = compile_effective_v2_config(config, vec![account], V2ProjectionOptions::default()).unwrap();

    assert_eq!(effective.accounts.len(), 1);
    assert_eq!(
      effective
        .compiled
        .gateway()
        .listeners()
        .values()
        .next()
        .unwrap()
        .bind()
        .port(),
      4242
    );
  }
}
