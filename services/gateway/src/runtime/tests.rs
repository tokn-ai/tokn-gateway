use super::*;

#[tokio::test]
async fn listener_failure_signals_and_awaits_sibling_cleanup() {
  let (shutdown_tx, shutdown_rx) = watch::channel(false);
  let (cleaned_tx, cleaned_rx) = tokio::sync::oneshot::channel();
  let servers: Vec<BoxFuture<'static, Result<()>>> = vec![
    Box::pin(async { anyhow::bail!("fixture bind failure") }),
    Box::pin(async {
      wait_for_shutdown(shutdown_rx).await;
      tokio::task::yield_now().await;
      cleaned_tx.send(()).unwrap();
      Ok(())
    }),
  ];
  let error = supervise_listeners(servers, shutdown_tx, std::future::pending())
    .await
    .unwrap_err();
  assert!(error.to_string().contains("fixture bind failure"));
  cleaned_rx.await.unwrap();
}

#[test]
fn remote_bind_override_cannot_bypass_compiled_authentication() {
  let configured = "127.0.0.1:4141".parse().unwrap();
  let mut args = BindOptions {
    host: Some("0.0.0.0".into()),
    insecure_allow_remote: true,
    ..BindOptions::default()
  };
  let error = listener_bind(configured, tokn_policy::ClientAuthPlan::None, &args).unwrap_err();
  assert!(error.to_string().contains("require client_auth"));
  assert_eq!(
    listener_bind(configured, tokn_policy::ClientAuthPlan::LocalKeys, &args).unwrap(),
    "0.0.0.0:4141".parse::<std::net::SocketAddr>().unwrap()
  );
  args.insecure_allow_remote = false;
  assert!(listener_bind(configured, tokn_policy::ClientAuthPlan::LocalKeys, &args).is_err());
}

#[test]
fn model_refresh_changes_require_restart() {
  let replacement = tokn_config::v2::parse_config(
    "schema_version = 2\n[defaults]\n[listeners.api]\nkind = 'llm_api'\nbind = '127.0.0.1:4141'\nclient_auth = 'none'\n[service.models]\nupstream_refresh_seconds = 60",
    std::path::Path::new("refresh.toml"),
  )
  .unwrap();
  assert!(matches!(
    v2::ensure_service_reload_compatible(&tokn_config::v2::ServiceSettings::default(), replacement.service()),
    Err(tokn_router::v2::ReloadError::RestartRequired(message)) if message == "model refresh settings changed"
  ));
}

#[cfg(unix)]
#[tokio::test]
async fn worker_reports_requests_with_persistence_disabled() -> Result<()> {
  check_worker_telemetry(false).await
}

#[cfg(unix)]
#[tokio::test]
async fn worker_reports_persistence_alongside_request_progress() -> Result<()> {
  check_worker_telemetry(true).await
}

#[cfg(unix)]
async fn check_worker_telemetry(enabled: bool) -> Result<()> {
  use crate::progress::{worker_persistence, worker_progress, worker_socket_path, workers_persistence};
  use std::time::Duration;
  use tokn_router::dispatch::{DispatchContext, RequestDispatcher, RequestOrigin};
  use tokn_router::ipc::{WorkerEndpoint, WorkerPool};

  let temp = tempfile::tempdir()?;
  let path = temp.path().join("worker.toml");
  let directory = crate::supervision::runtime_dir(&path)?;
  let worker_id = uuid::Uuid::new_v4().simple().to_string();
  let socket_path = worker_socket_path(&directory, &worker_id)?;
  assert!(worker_socket_path(&directory, &"../".repeat(12)).is_err());
  let compiled = tokn_config::v2::parse_config(
    &format!(
      r#"
schema_version = 2
[listeners.api]
kind = "llm_api"
bind = "{}"
client_auth = "none"
[profiles.work]
route = "shared"
binding = {{ path = "/v1" }}
[routes.shared]
kind = "managed"
provider = {{ kind = "any" }}
providers = ["openai"]
model = {{ kind = "capability" }}
operation = "translate_compatible"
[service.models]
enabled = false
[service.persistence]
enabled = {enabled}
usage_db_path = {:?}
sessions_db_path = {:?}
requests_dir = {:?}
"#,
      SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 4141)),
      temp.path().join("usage.db"),
      temp.path().join("sessions.db"),
      temp.path().join("requests"),
    ),
    &path,
  )?;
  let pool = WorkerPool::new(vec![WorkerEndpoint {
    worker_id: worker_id.clone(),
    socket_path: socket_path.clone(),
    weight: 1,
  }])?;
  let (stop, stopped) = tokio::sync::oneshot::channel();
  let worker = tokio::spawn(serve(
    RuntimeConfig {
      compiled,
      accounts: vec![],
    },
    RuntimeMode::Worker {
      socket_path,
      frontend_maintenance_dir: None,
    },
    |_| unreachable!(),
    EventObservers::default,
    async {
      stopped.await?;
      Ok(())
    },
  ));
  let check = tokio::time::timeout(Duration::from_secs(5), async {
    while worker_progress(&path, &worker_id).await.is_err() {
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let status = worker_persistence(&path, &worker_id).await?;
    assert_eq!(status.is_some(), enabled);
    let missing = uuid::Uuid::new_v4().simple().to_string();
    let statuses = workers_persistence(&path, [missing.as_str(), worker_id.as_str()]).await;
    assert!(!statuses.contains_key(&missing));
    assert_eq!(statuses.get(&worker_id), status.as_ref());
    let context = DispatchContext {
      listener_id: "api".into(),
      origin: RequestOrigin::Api,
      access: tokn_access::AccessContext::unrestricted(),
      local_addr: None,
      peer_addr: None,
    };
    // With no accounts the worker rejects this request without contacting an upstream.
    let request = hyper::Request::post("/v1/responses")
      .header("x-request-id", "req-progress-test")
      .header("content-type", "application/json")
      .body(r#"{"model":"test","input":"private"}"#.into())?;
    let response = pool.dispatch(context, request).await?;
    assert!(!response.status().is_success());
    loop {
      let rows = worker_progress(&path, &worker_id).await?;
      if let Some(row) = rows.first().filter(|row| !row.active) {
        assert_eq!(row.request_id, "req-progress-test");
        assert!(row.failed);
        assert!(!serde_json::to_string(&rows)?.contains("private"));
        if enabled {
          let status = worker_persistence(&path, &worker_id)
            .await?
            .expect("persistence enabled");
          assert_eq!(status.write_failures, 0);
          if status.last_write_ms.is_none() || status.queue_depth > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            continue;
          }
        }
        break Ok::<_, anyhow::Error>(());
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await;
  let _ = stop.send(());
  worker.await??;
  std::fs::remove_dir(directory)?;
  check?
}
