use crate::{
  config,
  gateway::{self, Gateway, GatewayStatus},
};

use tauri::Emitter;
pub(crate) use tokn_control::blocking;

#[tauri::command]
pub async fn control(
  app: tauri::AppHandle,
  state: tauri::State<'_, tokn_control::Control>,
  request: tokn_control::Command,
) -> Result<serde_json::Value, tokn_control::Error> {
  state
    .execute(request, move |progress| {
      let _ = app.emit("account-login-progress", progress);
    })
    .await
}

#[tauri::command]
pub async fn gateway_status(state: tauri::State<'_, Gateway>) -> Result<GatewayStatus, String> {
  state
    .status(blocking(config::address).await?)
    .await
    .map_err(|error| format!("{error:#}"))
}
#[tauri::command]
pub async fn start_gateway(state: tauri::State<'_, Gateway>) -> Result<(), String> {
  let (executable, path, address) =
    blocking(|| Ok((gateway::executable()?, config::path()?, config::address()?))).await?;
  state
    .start(tokio::process::Command::new(executable), path, address)
    .await
    .map_err(|error| format!("{error:#}"))
}
#[tauri::command]
pub async fn stop_gateway(state: tauri::State<'_, Gateway>) -> Result<(), String> {
  state.stop().await.map_err(|error| format!("{error:#}"))
}
#[tauri::command]
pub async fn reload_gateway() -> Result<String, String> {
  let (executable, path) = blocking(|| Ok((gateway::executable()?, config::path()?))).await?;
  gateway::reload(tokio::process::Command::new(executable), path)
    .await
    .map_err(|error| format!("{error:#}"))
}
