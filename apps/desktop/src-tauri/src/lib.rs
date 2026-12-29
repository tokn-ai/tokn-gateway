mod commands;
mod config;
mod config_apply;
mod gateway;

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager;

pub fn run() {
  let exiting = AtomicBool::new(false);
  tauri::Builder::default()
    .manage(gateway::Gateway::default())
    .invoke_handler(tauri::generate_handler![
      commands::gateway_status,
      commands::start_gateway,
      commands::stop_gateway,
      commands::reload_gateway,
      config_apply::apply_configuration,
      commands::control
    ])
    .setup(|app| {
      app.manage(tokn_control::Control::new(config::path()?, tokn_auth::default_auth_path()?).with_local_imports());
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
