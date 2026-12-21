mod accounts;
mod commands;
mod config;
mod config_apply;
mod data;
mod gateway;
mod inspect;

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager;

pub fn run() {
  let exiting = AtomicBool::new(false);
  tauri::Builder::default()
    .manage(gateway::Gateway::default())
    .manage(accounts::Logins::default())
    .invoke_handler(tauri::generate_handler![
      commands::gateway_status,
      commands::gateway_runtime_status,
      commands::read_gateway_configuration,
      commands::start_gateway,
      commands::stop_gateway,
      commands::reload_gateway,
      commands::read_configuration,
      commands::validate_configuration,
      commands::save_configuration,
      commands::inspect_configuration_section,
      commands::edit_configuration_field,
      config_apply::apply_configuration,
      accounts::list_accounts,
      accounts::account_providers,
      accounts::edit_account,
      accounts::probe_account,
      accounts::import_account,
      accounts::begin_account_login,
      accounts::complete_account_login,
      accounts::cancel_account_login,
      commands::read_usage,
      commands::read_trends_period,
      commands::read_operation_breakdown,
      commands::read_transcription_activity,
      commands::read_storage_summary,
      commands::read_recent_requests,
      commands::read_live_requests,
      inspect::inspect_query
    ])
    .setup(|app| {
      gateway::monitor(app.handle().clone());
      Ok(())
    })
    .build(tauri::generate_context!())
    .expect("Failed to build Tokn Gateway")
    .run(move |app, event| {
      if let tauri::RunEvent::ExitRequested { api, .. } = event {
        if !exiting.swap(true, Ordering::SeqCst) {
          api.prevent_exit();
          let app = app.clone();
          tauri::async_runtime::spawn(async move {
            if let Err(error) = app.state::<gateway::Gateway>().stop().await {
              eprintln!("Gateway shutdown: {error:#}");
            }
            app.exit(0);
          });
        }
      }
    });
}
