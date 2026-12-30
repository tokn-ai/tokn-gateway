use crate::{commands::blocking, config, gateway};
use tokio::process::Command;

#[tauri::command]
pub async fn apply_configuration(revision: String) -> Result<String, String> {
  let (path, executable) = blocking(|| Ok((config::path()?, gateway::executable()?))).await?;
  tokn_control::config::apply(path.clone(), revision, async move {
    gateway::reload(Command::new(executable), path).await.map_err(|error| {
      // Only return the sidecar's reload category. Its diagnostics can contain
      // original source lines from outside the editable sections.
      let message = format!("{error:#}");
      if message.contains("reload requires restart:") {
        "The saved configuration needs a gateway restart to take effect."
      } else if message.contains("Upgrade and restart the frontend") {
        "Upgrade and restart the gateway to enable configuration reload."
      } else if message.contains("timed out") || message.contains("may have applied") {
        "The gateway did not confirm the reload. Check the running gateway before trying again."
      } else {
        "The gateway did not accept the saved configuration. Check the gateway log for details."
      }
      .to_string()
    })
  })
  .await
}
