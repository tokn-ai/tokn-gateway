use super::*;
use nix::{
  sys::signal::{kill, Signal},
  unistd::Pid,
};
use std::{
  io,
  net::Ipv4Addr,
  path::Path,
  sync::atomic::{AtomicUsize, Ordering},
};
use tokio::net::TcpListener;

// Use explicit listener ports below macOS's default ephemeral client range.
// Outbound test connections cannot then take a candidate before the real
// frontend binds it. Allocate each candidate once per test run.
const FIRST_TEST_PORT: u16 = 24_000;
const TEST_PORT_COUNT: u16 = 8_000;
static NEXT_TEST_PORT: AtomicUsize = AtomicUsize::new(0);

fn bundled_gateway(home: &Path) -> Command {
  let executable = std::env::var_os("TOKN_DESKTOP_TEST_GATEWAY").expect("gateway binary path");
  let mut command = Command::new(executable);
  command.env("TOKN_ROUTER_HOME", home);
  command
}

fn next_test_address() -> SocketAddr {
  let next = NEXT_TEST_PORT.fetch_add(1, Ordering::Relaxed);
  let port_count = usize::from(TEST_PORT_COUNT);
  assert!(next < port_count, "no fixture listener ports were available");
  // Start at different offsets in concurrent invocations of the test binary.
  let offset = std::process::id().wrapping_mul(257) as usize % port_count;
  let port = FIRST_TEST_PORT + ((offset + next) % port_count) as u16;
  SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

async fn reserve_port() -> TcpListener {
  loop {
    match TcpListener::bind(next_test_address()).await {
      Ok(listener) => return listener,
      Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
      Err(error) => panic!("could not reserve a fixture listener: {error}"),
    }
  }
}

async fn start_fixture(gateway: &Gateway, home: &Path) -> Result<(PathBuf, SocketAddr)> {
  start_configured_fixture(gateway, home, write_config).await
}

async fn start_configured_fixture(
  gateway: &Gateway,
  home: &Path,
  configure: impl Fn(&Path, SocketAddr) -> PathBuf,
) -> Result<(PathBuf, SocketAddr)> {
  let mut retries = 4;
  loop {
    // Let Gateway::start do the first bind. Binding and closing a test socket
    // here creates an extra handoff before the gateway's own port check.
    let address = next_test_address();
    let config = configure(home, address);
    let frontend_log = tokn_gateway::supervision::runtime_dir(&config)?.join("frontend.log");
    let log_len = std::fs::metadata(&frontend_log).map_or(0, |metadata| metadata.len() as usize);
    match gateway.start(bundled_gateway(home), config.clone(), address).await {
      Ok(()) => return Ok((config, address)),
      Err(error) => {
        if retries == 0 || !port_collision(&error, &frontend_log, log_len) {
          return Err(error);
        }
        retries -= 1;
      }
    }
  }
}

fn port_collision(error: &anyhow::Error, frontend_log: &Path, log_len: usize) -> bool {
  if error
    .downcast_ref::<io::Error>()
    .is_some_and(|error| error.kind() == io::ErrorKind::AddrInUse)
  {
    return true;
  }
  // The frontend is a subprocess, so a second bind failure is only visible
  // in its log. Inspect newly appended lines from this fixture's latest launch.
  let bind_error = format!(
    "error: {}",
    io::Error::from_raw_os_error(nix::errno::Errno::EADDRINUSE as i32)
  );
  std::fs::read_to_string(frontend_log).is_ok_and(|log| {
    log
      .get(log_len..)
      .is_some_and(|new_lines| new_lines.lines().any(|line| line == bind_error))
  })
}

fn write_config(home: &Path, address: SocketAddr) -> PathBuf {
  let config = home.join("config.toml");
  let source = format!(
    r#"schema_version = 2
[defaults]
[listeners.local]
kind = "llm_api"
bind = "{address}"
client_auth = "none"
[service.persistence]
enabled = false
usage_db_path = "{}/usage.db"
sessions_db_path = "{}/sessions.db"
requests_dir = "{}/requests"
[service.logging]
target = "stderr"
[service.models]
enabled = false
"#,
    home.display(),
    home.display(),
    home.display()
  );
  std::fs::write(&config, source).unwrap();
  config
}

async fn worker_ids(address: SocketAddr) -> Vec<String> {
  let response = client()
    .unwrap()
    .get(format!("http://{address}/admin/workers"))
    .header("x-tokn-admin", "workers")
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap();
  let status: serde_json::Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
  status["workers"]
    .as_array()
    .unwrap()
    .iter()
    .map(|worker| worker["worker_id"].as_str().unwrap().to_owned())
    .collect()
}

async fn worker_id(address: SocketAddr) -> String {
  let mut workers = worker_ids(address).await;
  assert_eq!(workers.len(), 1);
  workers.pop().unwrap()
}

async fn wait_port_released(address: SocketAddr) {
  tokio::time::timeout(Duration::from_secs(10), async {
    while TcpListener::bind(address).await.is_err() {
      tokio::time::sleep(Duration::from_millis(25)).await;
    }
  })
  .await
  .expect("frontend released its API listener");
}

/// The test relinquishes its real frontend during takeover. Keep its identity
/// for teardown, including on panic. Only signal a live peer on this fixture's
/// private control socket if the kernel still identifies the original process.
struct TestFrontend {
  socket: PathBuf,
  pid: Pid,
}

impl TestFrontend {
  fn capture(config: &Path) -> Self {
    let socket = tokn_gateway::supervision::runtime_dir(config)
      .unwrap()
      .join("frontend.sock");
    let (_, pid) = Self::peer(&socket).unwrap();
    Self { socket, pid }
  }

  fn peer(path: &Path) -> std::io::Result<(tokio::net::UnixStream, Pid)> {
    let stream = std::os::unix::net::UnixStream::connect(path)?;
    stream.set_nonblocking(true)?;
    let stream = tokio::net::UnixStream::from_std(stream)?;
    let pid = stream
      .peer_cred()?
      .pid()
      .filter(|pid| *pid > 1)
      .ok_or_else(|| std::io::Error::other("missing frontend peer PID"))?;
    Ok((stream, Pid::from_raw(pid)))
  }
}

impl Drop for TestFrontend {
  fn drop(&mut self) {
    if let Ok((_connection, pid)) = Self::peer(&self.socket) {
      if pid == self.pid {
        let _ = kill(self.pid, Signal::SIGTERM);
      }
    }
  }
}

#[test]
fn live_delay_tracks_the_oldest_waiting_event_across_workers() {
  let statuses = [
    PersistenceStatus {
      pending_bodies: 12,
      write_failures: 3,
      oldest_pending_ms: 90_000,
      ..Default::default()
    },
    PersistenceStatus {
      queue_depth: 1,
      oldest_pending_ms: 6_000,
      ..Default::default()
    },
    PersistenceStatus {
      queue_depth: 40,
      oldest_pending_ms: 100,
      ..Default::default()
    },
  ];
  assert_eq!(oldest_pending_write_ms(std::iter::empty()), None);
  assert_eq!(oldest_pending_write_ms(statuses[..1].iter()), None);
  assert_eq!(oldest_pending_write_ms(statuses.iter()), Some(6_000));
}

#[tokio::test]
#[ignore = "requires TOKN_DESKTOP_TEST_GATEWAY and loopback sockets"]
async fn bundled_gateway_start_reload_stop() {
  let dir = tempfile::tempdir().unwrap();
  let gateway = Gateway::default();
  assert!(runtime_status(&dir.path().join("config.toml"), true)
    .await
    .unwrap()
    .is_none());
  let (config, address) = start_fixture(&gateway, dir.path()).await.unwrap();
  let managed = gateway.status(address).await.unwrap();
  assert_eq!(managed.ownership, "managed");
  let original_worker = worker_id(address).await;
  let runtime = runtime_status(&config, true)
    .await
    .unwrap()
    .expect("the frontend is listening");
  assert_ne!(Some(runtime.frontend_pid), managed.pid);
  assert_eq!(runtime.main_worker_id.as_deref(), Some(original_worker.as_str()));
  assert_eq!(runtime.workers.len(), 1);
  assert!(matches!(runtime.workers[0].state, WorkerState::Current));
  assert!(runtime.workers[0].persistence.is_none());
  let snapshot = live_requests(config.clone()).await.unwrap().unwrap();
  assert_eq!(snapshot.workers, 1);
  assert_eq!(snapshot.reporting, 1);
  assert_eq!(snapshot.in_flight, 0);
  let document = crate::config::read_workspace(&config).unwrap();
  crate::config::save_workspace(
    &config,
    &document.revision,
    vec![crate::config::ConfigEdit {
      section: "profiles".into(),
      toml: "[profiles.applied]\nroute = 'default'\n".into(),
    }],
  )
  .unwrap();
  let client = client().unwrap();
  let providers = format!("http://{address}/applied/v1/providers");
  assert_eq!(
    client.get(&providers).send().await.unwrap().status(),
    reqwest::StatusCode::NOT_FOUND
  );
  let other = tempfile::tempdir().unwrap();
  let other_config = write_config(other.path(), address);
  assert!(reload(bundled_gateway(other.path()), other_config).await.is_err());
  assert!(reload(bundled_gateway(dir.path()), config.clone())
    .await
    .unwrap()
    .contains("generation"));
  let response = client.get(&providers).send().await.unwrap();
  assert_eq!(response.status(), reqwest::StatusCode::OK);
  let discovery: serde_json::Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
  assert_eq!(discovery["object"], "list");
  assert_eq!(worker_id(address).await, original_worker);
  drop(client);
  gateway.stop().await.unwrap();
  assert_eq!(gateway.status(address).await.unwrap().ownership, "none");
  assert!(runtime_status(&config, true).await.unwrap().is_none());
  TcpListener::bind(address).await.expect("stop releases the API port");
}

#[tokio::test]
#[ignore = "requires TOKN_DESKTOP_TEST_GATEWAY and loopback sockets"]
async fn bundled_gateway_preserves_an_existing_frontend_and_worker() {
  let dir = tempfile::tempdir().unwrap();
  let owner = Gateway::default();
  let (_, original) = start_fixture(&owner, dir.path()).await.unwrap();
  let original_worker = worker_id(original).await;

  // Editing the bind leaves the old frontend on its original port. The new
  // port passes Desktop's TCP preflight, but the control socket is occupied.
  let desktop = Gateway::default();
  let error = start_fixture(&desktop, dir.path()).await.unwrap_err();
  let message = format!("{error:#}");
  assert!(
    message.contains("frontend already owns this configuration"),
    "{message}"
  );
  desktop.stop().await.unwrap();
  assert_eq!(desktop.status(original).await.unwrap().ownership, "external");
  assert_eq!(worker_id(original).await, original_worker);
  owner.stop().await.unwrap();
  assert!(TcpListener::bind(original).await.is_ok());
}

#[tokio::test]
#[ignore = "requires TOKN_DESKTOP_TEST_GATEWAY and loopback sockets"]
async fn bundled_gateway_releases_the_frontend_if_the_managed_process_is_killed() {
  let home = tempfile::tempdir().unwrap();
  let gateway = Gateway::default();
  let (config, address) = start_fixture(&gateway, home.path()).await.unwrap();
  let _cleanup = TestFrontend::capture(&config);
  gateway
    .child
    .lock()
    .await
    .as_mut()
    .unwrap()
    .process
    .kill()
    .await
    .unwrap();
  wait_port_released(address).await;
  assert_eq!(gateway.status(address).await.unwrap().ownership, "none");
}

#[tokio::test]
#[ignore = "requires TOKN_DESKTOP_TEST_GATEWAY and loopback sockets"]
async fn bundled_gateway_hands_off_to_an_external_worker() {
  exercise_external_worker(false).await;
}

#[tokio::test]
#[ignore = "requires TOKN_DESKTOP_TEST_GATEWAY and loopback sockets"]
async fn bundled_gateway_stop_with_an_external_candidate_preserves_service() {
  exercise_external_worker(true).await;
}

async fn exercise_external_worker(candidate: bool) {
  let home = tempfile::tempdir().unwrap();
  let desktop = Gateway::default();
  let (config, address) = start_fixture(&desktop, home.path()).await.unwrap();
  let frontend = TestFrontend::capture(&config);
  let original = worker_id(address).await;
  let mut command = bundled_gateway(home.path());
  command.arg("--config").arg(&config).args(["worker", "start"]);
  if candidate {
    command.arg("--candidate");
  }
  let mut external = command
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .kill_on_drop(true)
    .spawn()
    .unwrap();
  let external_id = tokio::time::timeout(Duration::from_secs(10), async {
    loop {
      assert!(external.try_wait().unwrap().is_none(), "external worker exited early");
      let status = desktop.status(address).await.unwrap();
      let ids = worker_ids(address).await;
      if let Some(id) = ids.iter().find(|id| **id != original) {
        if candidate {
          assert!(ids.contains(&original), "the desktop worker must still be registered");
          assert_eq!(status.ownership, "managed");
          break id.clone();
        } else if status.ownership == "external" {
          assert!(status.last_error.is_none(), "expected a clean handoff");
          break id.clone();
        }
      }
      tokio::time::sleep(Duration::from_millis(25)).await;
    }
  })
  .await
  .expect("external worker registration completed");
  if candidate {
    let conflict = reload(bundled_gateway(home.path()), config.clone())
      .await
      .unwrap_err()
      .to_string();
    assert!(conflict.contains("one current worker and no rollout"), "{conflict}");
  }
  desktop.stop().await.unwrap();
  assert_eq!(desktop.status(address).await.unwrap().ownership, "external");
  assert_eq!(worker_id(address).await, external_id);
  let discovery = client()
    .unwrap()
    .get(format!("http://{address}/v1/providers"))
    .send()
    .await
    .unwrap();
  assert_eq!(discovery.status(), reqwest::StatusCode::OK);
  drop(discovery);

  // The external worker accepts a compatible reload and reports a restart-only
  // edit as a conflict. Both outcomes must reach the user initiating Apply.
  assert!(reload(bundled_gateway(home.path()), config.clone())
    .await
    .unwrap()
    .contains("generation"));
  let replacement = reserve_port().await;
  write_config(home.path(), replacement.local_addr().unwrap());
  let conflict = reload(bundled_gateway(home.path()), config)
    .await
    .unwrap_err()
    .to_string();
  assert!(conflict.contains("reload requires restart"), "{conflict}");
  assert!(healthy(address).await);
  drop(frontend);
  tokio::time::timeout(Duration::from_secs(10), external.wait())
    .await
    .unwrap()
    .unwrap();
  wait_port_released(address).await;
}

#[tokio::test]
async fn refuses_an_external_listener_and_stop_does_not_close_it() {
  let listener = reserve_port().await;
  let address = listener.local_addr().unwrap();
  let gateway = Gateway::default();
  assert!(gateway
    .start(Command::new("/nonexistent"), "/nonexistent".into(), address)
    .await
    .is_err());
  gateway.stop().await.unwrap();
  assert!(tokio::net::TcpStream::connect(address).await.is_ok());
}
#[tokio::test]
async fn stops_and_reaps_owned_process() {
  let process = Command::new("/bin/cat")
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .unwrap();
  let gateway = Gateway {
    child: Mutex::new(Some(ManagedGateway::new(process).unwrap())),
    ..Gateway::default()
  };
  gateway.stop().await.unwrap();
  assert!(gateway.child.lock().await.is_none());
}

#[tokio::test]
#[ignore = "requires TOKN_DESKTOP_TEST_GATEWAY and loopback sockets"]
async fn live_stream_matches_its_recorded_request() -> Result<()> {
  use tokio::io::AsyncWriteExt;
  let dir = tempfile::tempdir()?;
  let gateway = Gateway::default();
  let upstream = reserve_port().await;
  let base = upstream.local_addr()?;
  let (config, address) = start_configured_fixture(&gateway, dir.path(), |home, address| {
    let config = write_config(home, address);
    let source = std::fs::read_to_string(&config)
      .unwrap()
      .replace(
        "[defaults]",
        &format!(
          r#"
[profiles.default]
route = "relay"
[routes.relay]
kind = "relay"
destination = {{ kind = "fixed_provider", provider = "local" }}
credentials = {{ kind = "client" }}
[providers.local]
driver = "openai"
base_url = "http://{base}/v1"
"#
        ),
      )
      .replacen("enabled = false", "enabled = true", 1);
    std::fs::write(&config, source).unwrap();
    config
  })
  .await?;

  let (release, released) = tokio::sync::oneshot::channel();
  let first = "data: {\"id\":\"fixture\",\"choices\":[{\"delta\":{\"content\":\"sample\"}}]}\n\n";
  let last = "data: [DONE]\n\n";
  let sender = tokio::spawn(async move {
    let (mut stream, _) = upstream.accept().await?;
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
      request.push(stream.read_u8().await?);
    }
    let header = String::from_utf8(request)?;
    let size = header
      .lines()
      .filter_map(|line| line.split_once(':'))
      .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
      .context("expected a request length")?
      .1
      .trim()
      .parse::<usize>()?;
    stream.read_exact(&mut vec![0; size]).await?;
    let headers = format!(
      "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
      first.len() + last.len()
    );
    stream.write_all(headers.as_bytes()).await?;
    stream.write_all(first.as_bytes()).await?;
    released.await?;
    stream.write_all(last.as_bytes()).await?;
    Ok::<_, anyhow::Error>(())
  });
  let mut response = reqwest::Client::builder()
    .no_proxy()
    .timeout(Duration::from_secs(10))
    .build()?
    .post(format!("http://{address}/v1/chat/completions"))
    .header("content-type", "application/json")
    .body(r#"{"model":"fixture","messages":[],"stream":true}"#)
    .send()
    .await?
    .error_for_status()?;
  assert!(response.chunk().await?.is_some());
  let progress = tokio::time::timeout(Duration::from_secs(5), async {
    loop {
      let snapshot = live_requests(config.clone()).await.unwrap().unwrap();
      if let Some(row) = snapshot
        .requests
        .into_iter()
        .find(|row| row.active && row.received_bytes > 0)
      {
        break row;
      }
      tokio::time::sleep(Duration::from_millis(40)).await;
    }
  })
  .await?;
  assert_eq!(progress.received_bytes, first.len() as u64);
  assert!(progress.elapsed_ms > 0);
  let runtime = runtime_status(&config, true).await?.unwrap();
  assert!(runtime.workers[0].persistence.is_some());
  let runtime = runtime_status(&config, false).await?.unwrap();
  assert!(runtime.workers[0].persistence.is_none());
  release.send(()).unwrap();
  response.bytes().await?;
  sender.await??;
  gateway.stop().await?;
  let saved = tokn_viewer::requests_in_window(
    &dir.path().join("requests"),
    progress.started_at_ms,
    progress.started_at_ms + i64::try_from(progress.elapsed_ms)?,
    &[],
  )?
  .pop()
  .unwrap();
  assert_eq!(saved.request_id, progress.request_id);
  assert_eq!(saved.started_at_ms, progress.started_at_ms);
  assert_eq!(saved.status, Some(200));
  assert!(saved.elapsed_ms.is_some());
  Ok(())
}
