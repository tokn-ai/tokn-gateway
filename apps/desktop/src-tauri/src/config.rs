use anyhow::{Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
  net::SocketAddr,
  path::{Path, PathBuf},
};
use tokn_policy::{ClientAuthPlan, ListenerKind, ListenerPlan};

mod routing;
mod workspace;
pub use routing::RoutingOverview;
pub use workspace::{
  check_workspace_revision, edit_workspace_field, inspect_workspace_section, read_workspace, save_workspace,
  validate_workspace, ConfigDocument, ConfigEdit, ConfigSection,
};

#[derive(Serialize)]
pub struct GatewayConfiguration {
  pub config_path: String,
  pub listeners: Vec<GatewayListener>,
}

#[derive(Serialize)]
pub struct GatewayListener {
  id: String,
  kind: &'static str,
  address: String,
  client_auth: &'static str,
}

pub fn path() -> Result<PathBuf> {
  // An environment override supports isolated local testing without exposing
  // arbitrary filesystem writes to the webview.
  Ok(
    std::env::var_os("TOKN_DESKTOP_CONFIG")
      .map(PathBuf::from)
      .unwrap_or(tokn_config::paths::config_path()?),
  )
}

pub fn load() -> Result<tokn_config::v2::CompiledConfig> {
  load_from(&path()?)
}

fn load_from(path: &Path) -> Result<tokn_config::v2::CompiledConfig> {
  tokn_config::load_config(Some(path)).map_err(workspace::diagnostic)
}

pub fn gateway_configuration() -> Result<GatewayConfiguration> {
  let path = path()?;
  let config = load_from(&path)?;
  let listeners = config
    .gateway()
    .listeners()
    .iter()
    .map(|(id, listener)| GatewayListener {
      id: id.to_string(),
      kind: match listener.kind() {
        ListenerKind::LlmApi => "llm_api",
        ListenerKind::ForwardProxy => "forward_proxy",
      },
      address: listener.bind().to_string(),
      client_auth: match listener.client_auth() {
        ClientAuthPlan::None => "none",
        ClientAuthPlan::LocalKeys => "local_keys",
      },
    })
    .collect();
  Ok(GatewayConfiguration {
    config_path: path.display().to_string(),
    listeners,
  })
}

pub fn address() -> Result<SocketAddr> {
  load()?
    .gateway()
    .listeners()
    .values()
    .filter_map(|listener| match listener {
      ListenerPlan::LlmApi(api) => Some(api.bind()),
      ListenerPlan::ForwardProxy(_) => None,
    })
    .find(|address| address.ip().is_loopback() && address.port() != 0)
    .context("Configure a loopback llm_api listener to manage the gateway from Tokn Gateway")
}

fn revision(contents: &str) -> String {
  format!("{:x}", Sha256::digest(contents.as_bytes()))
}
