//! Transport for the same commands used by the Tauri application. All routes
//! are mounted by the listener owner behind the router's loopback guard.
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf, sync::Arc};
use tokn_control::{Command, Control, Error};
use tokn_gateway::ConfigUpdates;
use tokn_router::v2::ReloadError;

pub(super) fn routes(config: PathBuf, auth: PathBuf) -> Router {
  Router::new()
    .route("/", get(|| async { Html(include_str!("../../../control/index.html")) }))
    .route(
      "/admin/control/app.js",
      get(|| async {
        asset(
          "text/javascript; charset=utf-8",
          include_bytes!("../../../control/app.js.gz"),
        )
      }),
    )
    .route(
      "/admin/control/app.css",
      get(|| async { asset("text/css; charset=utf-8", include_bytes!("../../../control/app.css.gz")) }),
    )
    .route("/admin/control", post(invoke))
    .route("/admin/control/gateway", post(gateway))
    .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
    .with_state(Arc::new(Control::new(config, auth)))
}

fn asset(mime: &'static str, compressed: &'static [u8]) -> impl IntoResponse {
  (
    [(header::CONTENT_TYPE, mime), (header::CONTENT_ENCODING, "gzip")],
    compressed,
  )
}

async fn invoke(State(control): State<Arc<Control>>, Json(command): Json<Command>) -> Response {
  match control.execute(command, |_| {}).await {
    Ok(value) => Json(value).into_response(),
    Err(error) => {
      let status = match &error {
        Error::Message(_) => StatusCode::BAD_REQUEST,
        Error::Inspect(error) => StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
      };
      (status, Json(error)).into_response()
    }
  }
}

#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
enum GatewayCommand {
  GatewayStatus {},
  ReloadGateway {},
  ApplyConfiguration { revision: String },
}

async fn gateway(
  State(control): State<Arc<Control>>,
  Extension(address): Extension<SocketAddr>,
  Extension(updates): Extension<ConfigUpdates>,
  Json(command): Json<GatewayCommand>,
) -> Result<Json<Value>, (StatusCode, Json<String>)> {
  let result = match command {
    GatewayCommand::GatewayStatus {} => {
      return Ok(Json(json!({
        "state": "running",
        "ownership": "local",
        "address": address,
        "pid": std::process::id(),
        "last_error": null,
        "version": tokn_core::util::version::full(),
        "configuration": updates.status().await,
      })))
    }
    GatewayCommand::ReloadGateway {} => reload(&updates).await,
    GatewayCommand::ApplyConfiguration { revision } => {
      tokn_control::config::apply(control.config_path().to_owned(), revision, reload(&updates)).await
    }
  };
  result
    .map(|message| Json(Value::String(message)))
    .map_err(|message| (StatusCode::CONFLICT, Json(message)))
}

async fn reload(updates: &ConfigUpdates) -> Result<String, String> {
  match updates.reload().await {
    Ok(report) => Ok(format!(
      "Applied configuration generation {} with {} accounts.",
      report.generation, report.accounts
    )),
    Err(ReloadError::RestartRequired(_)) => {
      Err("The saved configuration needs a gateway restart to take effect.".into())
    }
    Err(ReloadError::ActivationUnconfirmed { .. }) => {
      Err("The worker did not confirm activation. Check Gateway before retrying.".into())
    }
    Err(ReloadError::Conflict(_)) => Err("Waiting for a single serving worker to apply the changes.".into()),
    Err(_) => Err("The gateway could not reload the saved configuration. Check the gateway log for details.".into()),
  }
}
