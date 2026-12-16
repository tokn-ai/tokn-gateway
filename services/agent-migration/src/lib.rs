//! Agent binding helpers for local tools that should route through
//! `tokn-router` profiles.

mod adapter;
mod adapters;
mod config;
mod gateway;
mod gateway_profiles;
mod jsonc;
mod manifest;
mod opencode_markdown;
mod projection;
mod reconcile;
mod status;

use gateway::Gateway;
use tokn_auth::AuthStore;
use tokn_config::Account;

pub use config::{agent_config_path, load_agent_config, AgentIntegrationConfig, AGENT_CONFIG_SCHEMA_VERSION};
pub use manifest::FileBackup;
pub use reconcile::{
  apply_reconcile, import_accounts, plan_reconcile, unlink, unlink_with_legacy_root, AgentProfileLayout, ApplyReport,
  FileAction, ImportReport, ImportRequest, PlannedEdit, ReconcilePlan, ReconcileRequest, UnlinkReport, UnlinkRequest,
};
pub use status::{list_agents, show_agent, AgentBindingStatus, AgentStatus};

#[cfg(test)]
const TEST_GATEWAY: &str = r#"schema_version = 2
[defaults]
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
"#;

#[cfg(test)]
fn write_binding(path: &std::path::Path, profile: &str, source: &str) {
  std::fs::write(agent_config_path(path), format!("schema_version: 1\nagents:\n  opencode:\n    profile: {profile}\n    mode: route\n    account_source: {source}\n    sync: true\n")).unwrap();
}

fn effective_main_accounts<'a>(cfg: &'a Gateway, store: &'a AuthStore) -> impl Iterator<Item = &'a Account> + 'a {
  store.accounts.iter().filter(move |account| {
    account.enabled
      && cfg
        .defaults
        .providers
        .as_ref()
        .is_none_or(|providers| providers.contains(&account.provider))
      && cfg
        .defaults
        .accounts
        .as_ref()
        .is_none_or(|accounts| accounts.contains(&account.id))
  })
}
