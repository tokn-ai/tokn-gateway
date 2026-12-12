use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
  net::SocketAddr,
  path::{Path, PathBuf},
};
use tokn_config::files::{ConfigFragments, LegacyConfigSnapshot};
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
  client_auth: Option<&'static str>,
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

pub fn load() -> Result<tokn_config::SchemaConfig> {
  load_from(&path()?)
}

fn load_from(path: &Path) -> Result<tokn_config::SchemaConfig> {
  tokn_config::load_config(Some(path)).map_err(workspace::diagnostic)
}

pub fn gateway_configuration() -> Result<GatewayConfiguration> {
  let path = path()?;
  let config = load_from(&path)?;
  let listeners = match config {
    tokn_config::SchemaConfig::Legacy(loaded) => {
      let server = &loaded.config.server;
      let address = server.host.parse().map_or_else(
        |_| format!("{}:{}", server.host, server.port),
        |ip| SocketAddr::new(ip, server.port).to_string(),
      );
      vec![GatewayListener {
        id: "api".into(),
        kind: "llm_api",
        address,
        client_auth: None,
      }]
    }
    tokn_config::SchemaConfig::V2 { config, .. } => config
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
        client_auth: Some(match listener.client_auth() {
          ClientAuthPlan::None => "none",
          ClientAuthPlan::LocalKeys => "local_keys",
        }),
      })
      .collect(),
  };
  Ok(GatewayConfiguration {
    config_path: path.display().to_string(),
    listeners,
  })
}

pub fn address() -> Result<SocketAddr> {
  match load()? {
    tokn_config::SchemaConfig::Legacy(loaded) => {
      let host = &loaded.config.server.host;
      let ip = if host == "localhost" {
        "127.0.0.1".parse()?
      } else {
        host.parse()?
      };
      let address = SocketAddr::new(ip, loaded.config.server.port);
      if !address.ip().is_loopback() || address.port() == 0 {
        bail!("Configure a fixed loopback server address to manage the gateway");
      }
      Ok(address)
    }
    tokn_config::SchemaConfig::V2 { config, .. } => config
      .gateway()
      .listeners()
      .values()
      .filter_map(|listener| match listener {
        ListenerPlan::LlmApi(api) => Some(api.bind()),
        ListenerPlan::ForwardProxy(_) => None,
      })
      .find(|address| address.ip().is_loopback() && address.port() != 0)
      .context("Configure a loopback llm_api listener to manage the gateway from Tokn Gateway"),
  }
}

fn snapshot_revision(contents: &str, fragments: &ConfigFragments) -> String {
  let mut hash = Sha256::new();
  hash.update(revision(contents));
  hash.update(fragment_revision(fragments));
  format!("{:x}", hash.finalize())
}

fn fragment_revision(fragments: &ConfigFragments) -> String {
  let mut hash = Sha256::new();
  for (path, bytes) in fragments.iter() {
    hash.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
    hash.update(Sha256::digest(bytes));
  }
  format!("{:x}", hash.finalize())
}

fn revision(contents: &str) -> String {
  format!("{:x}", Sha256::digest(contents.as_bytes()))
}

fn parse_legacy_snapshot<'a>(contents: &str, fragments: &'a ConfigFragments) -> Result<LegacyConfigSnapshot<'a>> {
  // TOML error chains can include source lines from outside the routing editor.
  fragments
    .parse_legacy(contents)
    .map_err(|error| anyhow::Error::msg(error.to_string()))
}
