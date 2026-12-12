use crate::{commands::blocking, config, gateway};
use tokio::process::Command;

#[tauri::command]
pub async fn apply_configuration(revision: String) -> Result<String, String> {
  let checked_revision = revision.clone();
  let (path, executable, lock) = blocking(move || {
    let path = config::path()?;
    let lock = tokn_config::lock_config_file(&path)?;
    config::check_workspace_revision(&path, &checked_revision)?;
    Ok((path, gateway::executable()?, lock))
  })
  .await?;

  let result = gateway::reload(Command::new(executable), path.clone()).await;
  let verification = blocking(move || {
    let _lock = lock;
    config::check_workspace_revision(&path, &revision)
  })
  .await;
  match result {
    Ok(message) => {
      verification.map_err(|_| {
        "The gateway reloaded, but the saved file changed during Apply. Refresh from disk to review it.".to_owned()
      })?;
      Ok(message)
    }
    Err(error) => {
      // Runtime diagnostics can contain source lines outside the editable sections.
      // Keep that detail in the gateway log.
      let message = format!("{error:#}");
      if message.contains("reload requires restart:") {
        Err("The saved configuration needs a gateway restart to take effect.".into())
      } else if message.contains("Upgrade and restart the frontend") {
        Err("Upgrade and restart the gateway to enable configuration reload.".into())
      } else if message.contains("timed out") || message.contains("may have applied") {
        Err("The gateway did not confirm the reload. Check the running gateway before trying again.".into())
      } else {
        Err("The gateway did not accept the saved configuration. Check the gateway log for details.".into())
      }
    }
  }
}
