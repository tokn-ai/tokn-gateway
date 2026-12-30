use anyhow::Result;
use serde::Serialize;
use std::path::Path;
use tokn_policy::{ClientAuthPlan, ListenerKind};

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

pub fn load_from(path: &Path) -> Result<tokn_config::v2::CompiledConfig> {
  tokn_config::load_config(Some(path)).map_err(workspace::diagnostic)
}

pub fn gateway_configuration(path: &Path) -> Result<GatewayConfiguration> {
  let config = load_from(path)?;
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

fn revision(contents: &str) -> String {
  tokn_core::util::digest::sha256_hex(contents.as_bytes())
}

/// Keep the checked document stable across both a sidecar reload and an
/// in-process reload. An external editor may still bypass the advisory lock.
pub async fn apply(
  path: std::path::PathBuf,
  revision: String,
  reload: impl std::future::Future<Output = Result<String, String>>,
) -> Result<String, String> {
  let (path, revision, lock) = crate::blocking(move || {
    let lock = tokn_config::lock_config_file(&path)?;
    check_workspace_revision(&path, &revision)?;
    Ok((path, revision, lock))
  })
  .await?;
  let message = reload.await?;
  crate::blocking(move || {
    let _lock = lock;
    check_workspace_revision(&path, &revision)
  })
  .await
  .map_err(|_| {
    "The gateway reloaded, but the saved file changed during Apply. Refresh from disk to review it.".to_owned()
  })?;
  Ok(message)
}
