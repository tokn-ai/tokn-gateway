use crate::{
  config, data,
  gateway::{self, Gateway, GatewayRuntime, GatewayStatus},
};

pub(crate) async fn blocking<T: Send + 'static>(
  f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
  tokio::task::spawn_blocking(f)
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| format!("{error:#}"))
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
#[tauri::command(rename_all = "snake_case")]
pub async fn gateway_runtime_status(include_persistence: Option<bool>) -> Result<Option<GatewayRuntime>, String> {
  gateway::runtime_status(&blocking(config::path).await?, include_persistence.unwrap_or(false))
    .await
    .map_err(|error| format!("{error:#}"))
}
#[tauri::command]
pub async fn read_gateway_configuration() -> Result<config::GatewayConfiguration, String> {
  blocking(config::gateway_configuration).await
}
#[tauri::command]
pub async fn read_configuration() -> Result<config::ConfigDocument, String> {
  blocking(|| config::read_workspace(&config::path()?)).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn validate_configuration(revision: String, edits: Vec<config::ConfigEdit>) -> Result<(), String> {
  blocking(move || config::validate_workspace(&config::path()?, &revision, edits)).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn save_configuration(
  revision: String,
  edits: Vec<config::ConfigEdit>,
) -> Result<config::ConfigDocument, String> {
  blocking(move || config::save_workspace(&config::path()?, &revision, edits)).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn inspect_configuration_section(section: String, toml: String) -> Result<config::ConfigSection, String> {
  blocking(move || config::inspect_workspace_section(&section, &toml)).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn edit_configuration_field(
  section: String,
  toml: String,
  path: Vec<String>,
  value: String,
) -> Result<config::ConfigSection, String> {
  blocking(move || config::edit_workspace_field(&section, &toml, &path, &value)).await
}
#[tauri::command]
pub async fn read_usage() -> Result<Vec<data::UsageSummary>, String> {
  blocking(data::usage).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn read_trends_period(end_day: String, days: u16) -> Result<Vec<tokn_viewer::TrendDay>, String> {
  blocking(move || {
    let paths = config::load()?.service().persistence().resolve_paths()?;
    Ok(tokn_viewer::trends_period(&paths, &end_day, days)?)
  })
  .await
}

#[tauri::command]
pub async fn read_operation_breakdown(day: String, cursor: String) -> Result<tokn_viewer::OperationBreakdown, String> {
  blocking(move || {
    let paths = config::load()?.service().persistence().resolve_paths()?;
    Ok(tokn_viewer::operation_breakdown(&paths, &day, &cursor)?)
  })
  .await
}

#[tauri::command]
pub async fn read_transcription_activity(day: String) -> Result<tokn_viewer::TranscriptionActivity, String> {
  blocking(move || {
    let dir = config::load()?.service().persistence().resolve_paths()?.requests_dir;
    Ok(tokn_viewer::transcription_activity(&dir, &day)?)
  })
  .await
}

#[tauri::command]
pub async fn read_storage_summary() -> Result<tokn_viewer::StorageSummary, String> {
  blocking(data::storage_summary).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn read_recent_requests(active_starts_ms: Vec<i64>) -> Result<Vec<tokn_viewer::RecentRequest>, String> {
  blocking(move || {
    let dir = config::load()?.service().persistence().resolve_paths()?.requests_dir;
    let now_ms: i64 = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)?
      .as_millis()
      .try_into()?;
    Ok(tokn_viewer::requests_in_window(
      &dir,
      now_ms - tokn_gateway::progress::RECENT_WINDOW_MS,
      now_ms,
      &active_starts_ms,
    )?)
  })
  .await
}

#[tauri::command]
pub async fn read_live_requests() -> Result<Option<gateway::LiveSnapshot>, String> {
  gateway::live_requests(blocking(config::path).await?)
    .await
    .map_err(|error| format!("{error:#}"))
}
