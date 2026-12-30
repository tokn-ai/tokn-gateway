use anyhow::{Context, Result};
use std::{net::SocketAddr, path::PathBuf};
#[cfg(test)]
pub use tokn_control::config::{read_workspace, save_workspace, ConfigEdit};
use tokn_policy::ListenerPlan;

pub fn path() -> Result<PathBuf> {
  // An environment override supports isolated local testing without exposing
  // arbitrary filesystem writes to the webview.
  Ok(
    std::env::var_os("TOKN_DESKTOP_CONFIG")
      .map(PathBuf::from)
      .unwrap_or(tokn_config::paths::config_path()?),
  )
}

pub fn address() -> Result<SocketAddr> {
  tokn_control::config::load_from(&path()?)?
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
