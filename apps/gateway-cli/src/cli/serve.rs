mod control;

use crate::cli::config_context::log_warnings;
use anyhow::{Context, Result};
use clap::Args;
use std::future::Future;
use std::path::{Path, PathBuf};
use tokn_config::v2;
use tokn_core::util::shutdown::ShutdownSignal;
use tokn_gateway::runtime::{self, BindOptions, ReloadCandidate, ReloadRequest, RuntimeConfig, RuntimeMode};
use tokn_router::v2::ReloadError;

#[derive(Args, Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ServeArgs {
  /// Execute requests over one Unix socket instead of binding public listeners.
  #[arg(long, hide = true, conflicts_with_all = ["host", "port", "insecure_allow_remote"])]
  pub worker_socket: Option<PathBuf>,
  #[arg(long)]
  pub host: Option<String>,
  #[arg(long)]
  pub port: Option<u16>,
  #[command(flatten)]
  #[serde(flatten)]
  pub rollout: super::rollout::RolloutArgs,
  /// Allow non-loopback binding.
  #[arg(long)]
  pub insecure_allow_remote: bool,
  /// Skip outbound proxy for this run.
  #[arg(long)]
  pub no_proxy: bool,
}

impl ServeArgs {
  pub(super) fn bind_options(&self) -> BindOptions {
    BindOptions {
      host: self.host.clone(),
      port: self.port,
      insecure_allow_remote: self.insecure_allow_remote,
    }
  }
}

pub(super) async fn run_direct(cfg_path: Option<PathBuf>, args: ServeArgs) -> Result<()> {
  anyhow::ensure!(
    !args.rollout.ab_test,
    "--ab-test requires the Unix frontend/worker runtime"
  );
  args.rollout.policy()?;
  let source = RuntimeSource::new(cfg_path, args)?;
  let shutdown = ShutdownSignal::new().context("install shutdown signal handlers")?;
  run_runtime(source, None, async { shutdown.wait().await.map_err(Into::into) }).await
}

/// Every generation uses the same configuration path, credential store and launch options.
#[derive(Clone)]
pub(super) struct RuntimeSource {
  config_path: PathBuf,
  auth_path: PathBuf,
  pub(super) args: ServeArgs,
}

impl RuntimeSource {
  pub(super) fn new(cfg_path: Option<PathBuf>, args: ServeArgs) -> Result<Self> {
    Ok(Self {
      config_path: tokn_config::resolve_config_path(cfg_path.as_deref())?,
      auth_path: tokn_auth::default_auth_path()?,
      args,
    })
  }

  pub(super) fn watch(&self) -> Result<tokn_gateway::ConfigWatch> {
    let config = self.config_path.clone();
    let auth = self.auth_path.clone();
    let watch = tokn_gateway::ConfigWatch::new(move || {
      let mut paths = tokn_auth::AuthStore::discover_source_paths(&auth)?;
      paths.push(config.clone());
      Ok(paths)
    })?;
    Ok(watch.with_control_page(control::routes(self.config_path.clone(), self.auth_path.clone())))
  }

  pub(super) fn config_path(&self) -> &Path {
    &self.config_path
  }

  fn prepare(&self, raw: v2::RawConfig) -> Result<RuntimeConfig> {
    let mut compiled = v2::compile_config(&raw, self.config_path())?;
    if self.args.no_proxy {
      compiled.disable_outbound_proxy();
    }
    let accounts = tokn_auth::AuthStore::load(Some(&self.auth_path), None)?.accounts;
    let loaded = RuntimeConfig { compiled, accounts };
    log_warnings(self.config_path(), &loaded);
    Ok(loaded)
  }

  pub(super) fn load(&self) -> Result<RuntimeConfig> {
    self.prepare(v2::load_raw(self.config_path())?)
  }

  fn reload_candidate(&self, request: ReloadRequest) -> Result<ReloadCandidate, ReloadError> {
    let (config, revision) = match request {
      ReloadRequest::InProcess => (self.load().map_err(invalid_reload)?, None),
      #[cfg(unix)]
      ReloadRequest::Coordinated => {
        let (config, revision) = self.split_candidate()?;
        (config, Some(revision))
      }
    };
    Ok(ReloadCandidate { config, revision })
  }

  #[cfg(unix)]
  pub(super) fn split_candidate(&self) -> Result<(RuntimeConfig, String), ReloadError> {
    let path = self.config_path();
    // Hash the same decoded document we compile so a concurrent rewrite cannot
    // make different generations agree.
    let raw = v2::load_raw(path).map_err(invalid_reload)?;
    let mut source = serde_json::to_vec(&raw).map_err(invalid_reload)?;
    let loaded = self.prepare(raw).map_err(invalid_reload)?;
    let args = &self.args;
    let config_identity = tokn_gateway::supervision::config_identity(path).map_err(invalid_reload)?;
    let auth_identity = std::path::absolute(&self.auth_path).map_err(invalid_reload)?;
    serde_json::to_writer(
      &mut source,
      &(
        config_identity.as_os_str().as_encoded_bytes(),
        auth_identity.as_os_str().as_encoded_bytes(),
        &args.host,
        args.port,
        args.insecure_allow_remote,
        args.no_proxy,
        &loaded.accounts,
      ),
    )
    .map_err(invalid_reload)?;
    Ok((loaded, tokn_core::util::digest::sha256_hex(&source)))
  }
}

pub(super) async fn run_runtime<F>(
  source: RuntimeSource,
  frontend_maintenance_dir: Option<&Path>,
  shutdown: F,
) -> Result<()>
where
  F: Future<Output = Result<()>> + Send,
{
  let mode = runtime_mode(source.args.clone(), frontend_maintenance_dir, Some(&source))?;
  let loaded = source.load()?;
  runtime::serve(
    loaded,
    mode,
    move |request| source.reload_candidate(request),
    crate::server_runtime::event_observers,
    shutdown,
  )
  .await
}

fn runtime_mode(
  args: ServeArgs,
  frontend_maintenance_dir: Option<&Path>,
  source: Option<&RuntimeSource>,
) -> Result<RuntimeMode> {
  #[cfg(not(unix))]
  let _ = frontend_maintenance_dir;
  if let Some(socket_path) = args.worker_socket {
    #[cfg(unix)]
    return Ok(RuntimeMode::Worker {
      socket_path,
      frontend_maintenance_dir: frontend_maintenance_dir.map(Path::to_path_buf),
    });
    #[cfg(not(unix))]
    {
      let _ = socket_path;
      anyhow::bail!("Unix-socket worker mode is only supported on Unix");
    }
  }
  Ok(RuntimeMode::InProcess {
    bind: args.bind_options(),
    watch: source.map(RuntimeSource::watch).transpose()?,
  })
}

fn invalid_reload(error: impl std::fmt::Display) -> ReloadError {
  ReloadError::Invalid(format!("{error:#}"))
}

#[cfg(test)]
mod cors_tests;
#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests {
  use super::{test_support::*, *};
  use reqwest::{Client, StatusCode};
  use std::path::Path;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::{TcpListener, TcpStream};
  use tokio::sync::watch;

  #[cfg(unix)]
  #[tokio::test]
  async fn worker_socket_serves_without_binding_configured_tcp_ports() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = directory.path().join("worker.sock");
    let address = unused_loopback_addr();
    let compiled = tokn_config::v2::parse_config(
      &format!(
        r#"
schema_version = 2

[service.persistence]
enabled = false

[service.models]
enabled = false

[listeners.api]
kind = "llm_api"
bind = "{address}"
client_auth = "none"
"#
      ),
      Path::new("worker.toml"),
    )
    .unwrap();
    let mut args = v2_serve_args();
    args.worker_socket = Some(socket.clone());
    let (stop, stopped) = watch::channel(false);
    let server = tokio::spawn(serve_fixture(compiled, Vec::new(), args, None, stopped));
    let mut client = tokio::time::timeout(std::time::Duration::from_secs(5), async {
      loop {
        if let Ok(client) = tokio::net::UnixStream::connect(&socket).await {
          break client;
        }
        tokio::task::yield_now().await;
      }
    })
    .await
    .unwrap();
    let public = TcpListener::bind(address)
      .await
      .expect("worker mode must not claim the public API port");
    client
      .write_all(b"GET /_tokn/ready HTTP/1.1\r\nHost: localhost\r\n\r\n")
      .await
      .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    let (_, body) = response.split_once("\r\n\r\n").unwrap();
    let info: tokn_router::ipc::WorkerInfo = serde_json::from_str(body).unwrap();
    assert_eq!(info.listeners[0].listener_id, "api");
    drop(public);
    stop.send(true).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
      .await
      .unwrap()
      .unwrap()
      .unwrap();
    assert!(!socket.exists());
  }

  #[test]
  fn worker_cli_rejects_public_address_overrides() {
    use clap::Parser;
    let parsed =
      crate::cli::Cli::try_parse_from(["tokn-gateway", "serve", "--worker-socket", "/tmp/private/worker.sock"])
        .unwrap();
    let crate::cli::Cmd::Serve(args) = parsed.cmd else {
      panic!("expected serve command");
    };
    assert_eq!(
      args.worker_socket.as_deref(),
      Some(Path::new("/tmp/private/worker.sock"))
    );
    for option in ["--host", "--port", "--insecure-allow-remote"] {
      let mut argv = vec![
        "tokn-gateway",
        "serve",
        "--worker-socket",
        "/tmp/private/worker.sock",
        option,
      ];
      if option == "--host" {
        argv.push("127.0.0.1");
      }
      if option == "--port" {
        argv.push("4141");
      }
      assert!(crate::cli::Cli::try_parse_from(argv).is_err());
    }
  }

  fn v2_serve_args() -> ServeArgs {
    ServeArgs::default()
  }

  #[cfg(unix)]
  fn account(id: &str, provider: &str) -> tokn_core::account::AccountConfig {
    toml::from_str(&format!(
      "id = {id:?}\nprovider = {provider:?}\nenabled = true\napi_key = \"test-key\"\n"
    ))
    .unwrap()
  }

  fn v2_listener_config(
    api_addr: std::net::SocketAddr,
    proxy_addr: std::net::SocketAddr,
  ) -> tokn_config::v2::CompiledConfig {
    let config = format!(
      r#"
schema_version = 2

[service.persistence]
enabled = false

[service.models]
enabled = false

[listeners.api]
kind = "llm_api"
bind = "{api_addr}"
client_auth = "none"

[listeners.proxy]
kind = "forward_proxy"
bind = "{proxy_addr}"
client_auth = "none"
default_http_action = {{ kind = "reject" }}
default_connect = "reject"
"#
    );
    tokn_config::v2::parse_config(&config, Path::new("v2-serve-test.toml")).unwrap()
  }

  fn v2_reload_config(
    api_addr: std::net::SocketAddr,
    proxy_addr: std::net::SocketAddr,
    default_connect: &str,
    max_wire_bytes: usize,
  ) -> String {
    format!(
      r#"
schema_version = 2

[service.persistence]
enabled = false

[service.models]
enabled = false

[service.request_limits]
max_wire_bytes = {max_wire_bytes}

[listeners.api]
kind = "llm_api"
bind = "{api_addr}"
client_auth = "none"

[listeners.proxy]
kind = "forward_proxy"
bind = "{proxy_addr}"
client_auth = "none"
default_http_action = {{ kind = "reject" }}
default_connect = "{default_connect}"
"#
    )
  }

  async fn assert_connect_rejected(addr: std::net::SocketAddr) {
    let mut proxy = TcpStream::connect(addr).await.unwrap();
    proxy
      .write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
      .await
      .unwrap();
    let mut response = Vec::new();
    proxy.read_to_end(&mut response).await.unwrap();
    assert!(response.starts_with(b"HTTP/1.1 403 Forbidden"));
  }

  #[test]
  fn serving_rejects_unversioned_files_before_opening_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config.toml");
    let auth_path = dir.path().join("auth.yaml");
    let original = "[server]\nport = 4141\n[[accounts]]\nid = 'embedded'\nprovider = 'openai'\n";
    std::fs::write(&config_path, original).unwrap();
    let source = RuntimeSource {
      config_path: config_path.clone(),
      auth_path: auth_path.clone(),
      args: ServeArgs::default(),
    };
    let err = source.load().err().expect("unversioned configuration must fail");
    assert!(err.to_string().contains("schema_version = 2"), "{err}");
    assert_eq!(std::fs::read_to_string(config_path).unwrap(), original);
    assert!(!auth_path.exists());
  }

  #[test]
  fn no_proxy_validates_the_authored_policy_and_only_overrides_outbound_connections() {
    let dir = tempfile::tempdir().unwrap();
    let source = RuntimeSource {
      config_path: dir.path().join("config.toml"),
      auth_path: dir.path().join("auth.yaml"),
      args: ServeArgs {
        no_proxy: true,
        ..Default::default()
      },
    };
    let config = r#"schema_version = 2
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[service.outbound]
proxy_url = "http://127.0.0.1:3128"
"#;
    std::fs::write(source.config_path(), config).unwrap();
    let loaded = source.load().unwrap();
    assert_eq!(loaded.compiled.service().outbound(), &Default::default());
    assert_eq!(std::fs::read_to_string(source.config_path()).unwrap(), config);
    std::fs::write(source.config_path(), format!("{config}use_system_proxy = true\n")).unwrap();
    let error = source.load().err().expect("conflicting proxy settings must fail");
    assert!(error.to_string().contains("use_system_proxy"));
  }

  #[test]
  fn retired_projection_flags_are_rejected_by_the_cli() {
    use clap::Parser;
    for flag in ["--with-proxy", "--proxy-route-mode=exact"] {
      assert!(crate::cli::Cli::try_parse_from(["tokn-gateway", "serve", flag]).is_err());
    }
  }

  #[tokio::test]
  async fn native_v2_admin_reload_reads_disk_and_preserves_generation_on_restart_only_changes() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.toml");
    let auth_path = directory.path().join("auth.yaml");
    let api_addr = unused_loopback_addr();
    let proxy_addr = unused_loopback_addr();
    std::fs::write(
      &config_path,
      v2_reload_config(api_addr, proxy_addr, "reject", 1_048_576),
    )
    .unwrap();
    let source = RuntimeSource {
      config_path: config_path.clone(),
      auth_path,
      args: v2_serve_args(),
    };
    let loaded = source.load().unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_fixture(
      loaded.compiled,
      loaded.accounts,
      source.args.clone(),
      Some(source),
      shutdown_rx,
    ));
    wait_for_listener(api_addr).await;
    let client = Client::builder()
      .no_proxy()
      .timeout(std::time::Duration::from_secs(5))
      .build()
      .unwrap();

    std::fs::write(
      &config_path,
      v2_reload_config(api_addr, proxy_addr, "tunnel", 1_048_576),
    )
    .unwrap();
    let (status, body) = reload_config(&client, api_addr).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["generation"], 2);

    std::fs::write(
      &config_path,
      v2_reload_config(api_addr, proxy_addr, "reject", 2_097_152),
    )
    .unwrap();
    let (status, body) = reload_config(&client, api_addr).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["type"], "restart_required");
    assert!(body["error"]["message"]
      .as_str()
      .unwrap()
      .contains("request limits changed"));

    for setting in [
      "level = 'debug'",
      "format = 'json'",
      "target = 'stderr'",
      "dir = 'custom-logs'",
      "ansi = false",
      "include_spans = true",
    ] {
      std::fs::write(
        &config_path,
        format!(
          "{}\n[service.logging]\n{setting}\n",
          v2_reload_config(api_addr, proxy_addr, "tunnel", 1_048_576)
        ),
      )
      .unwrap();
      let (status, body) = reload_config(&client, api_addr).await;
      assert_eq!(status, StatusCode::CONFLICT, "{setting}");
      assert_eq!(body["error"]["type"], "restart_required");
      assert!(body["error"]["message"]
        .as_str()
        .unwrap()
        .contains("logging settings changed"));
    }

    std::fs::write(&config_path, "[server]\nport = 4141\n").unwrap();
    let (status, body) = reload_config(&client, api_addr).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["type"], "reload_failed");
    std::fs::write(
      &config_path,
      v2_reload_config(api_addr, proxy_addr, "reject", 1_048_576),
    )
    .unwrap();
    let (status, body) = reload_config(&client, api_addr).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["generation"], 3);
    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
  }

  #[cfg(unix)]
  #[test]
  fn split_revision_matches_only_the_same_config_and_credentials() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.toml");
    let alternate = directory.path().join("alternate.toml");
    let auth_path = directory.path().join("auth.yaml");
    let native = v2_reload_config(unused_loopback_addr(), unused_loopback_addr(), "reject", 1_048_576);
    std::fs::write(&config_path, &native).unwrap();
    std::fs::write(&alternate, &native).unwrap();
    let revision = |path: &std::path::Path| {
      RuntimeSource {
        config_path: path.to_owned(),
        auth_path: auth_path.clone(),
        args: v2_serve_args(),
      }
      .split_candidate()
      .unwrap()
      .1
    };
    let mut auth = tokn_auth::AuthStore::load(Some(&auth_path), None).unwrap();
    let mut credential = account("primary", "openai");
    credential.api_key = Some("first-test-key".to_owned().into());
    auth.upsert(credential.clone());
    auth.save().unwrap();
    let before_rotation = revision(&config_path);
    assert_eq!(before_rotation, revision(&config_path));
    assert_ne!(before_rotation, revision(&alternate));
    credential.api_key = Some("second-test-key".to_owned().into());
    auth.upsert(credential);
    auth.save().unwrap();
    let after_rotation = revision(&config_path);
    assert_ne!(before_rotation, after_rotation);
    std::fs::write(&config_path, format!("{native}\n[service.logging]\nlevel = 'debug'\n")).unwrap();
    assert_ne!(after_rotation, revision(&config_path));
  }

  #[tokio::test]
  async fn v2_serves_llm_api_and_forward_proxy_listeners_together() {
    let api_addr = unused_loopback_addr();
    let proxy_addr = unused_loopback_addr();
    let compiled = v2_listener_config(api_addr, proxy_addr);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_fixture(compiled, Vec::new(), v2_serve_args(), None, shutdown_rx));

    wait_for_listener(api_addr).await;
    wait_for_listener(proxy_addr).await;

    let mut api = TcpStream::connect(api_addr).await.unwrap();
    api
      .write_all(
        b"POST /v1/messages HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
      )
      .await
      .unwrap();
    let mut api_response = Vec::new();
    api.read_to_end(&mut api_response).await.unwrap();
    assert!(api_response.starts_with(b"HTTP/1.1 404 Not Found"));

    assert_connect_rejected(proxy_addr).await;

    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
  }

  #[tokio::test]
  async fn v2_listener_override_requires_exactly_one_listener() {
    let compiled = v2_listener_config(unused_loopback_addr(), unused_loopback_addr());
    let mut args = v2_serve_args();
    args.port = Some(4141);
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);

    let error = serve_fixture(compiled, Vec::new(), args, None, shutdown_rx)
      .await
      .unwrap_err();
    assert!(error.to_string().contains("exactly one listener"));
  }

  #[tokio::test]
  async fn v2_applies_bind_override_to_single_forward_proxy_listener() {
    let configured_addr = unused_loopback_addr();
    let override_addr = unused_loopback_addr();
    let config = format!(
      r#"
schema_version = 2

[service.persistence]
enabled = false

[service.models]
enabled = false

[listeners.proxy]
kind = "forward_proxy"
bind = "{configured_addr}"
client_auth = "none"
default_http_action = {{ kind = "reject" }}
default_connect = "reject"
"#
    );
    let compiled = tokn_config::v2::parse_config(&config, Path::new("v2-proxy-override.toml")).unwrap();
    let mut args = v2_serve_args();
    args.host = Some(override_addr.ip().to_string());
    args.port = Some(override_addr.port());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_fixture(compiled, Vec::new(), args, None, shutdown_rx));

    wait_for_listener(override_addr).await;
    assert_connect_rejected(override_addr).await;

    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
  }
}
