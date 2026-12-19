//! Read-only, process-local request telemetry from the private worker socket.

use serde::{Deserialize, Serialize};

#[cfg(all(unix, feature = "runtime"))]
mod tracker;
#[cfg(all(unix, feature = "runtime"))]
pub(crate) use tracker::ProgressTracker;

/// Include attempts started during the last five minutes, plus ongoing work.
pub const RECENT_WINDOW_MS: i64 = 5 * 60 * 1000;

/// Only request identifiers, labels, flags and counters cross the socket.
/// The request ID includes the attempt suffix used by request history.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct RequestProgress {
  pub request_id: String,
  pub started_at_ms: i64,
  pub elapsed_ms: u64,
  pub active: bool,
  pub status: Option<u16>,
  pub failed: bool,
  pub model: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub compaction: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub image_understanding: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub priority: Option<bool>,
  pub provider_id: Option<String>,
  pub account_id: Option<String>,
  pub endpoint: Option<String>,
  pub received_bytes: u64,
  pub sent_bytes: u64,
  pub input_tokens: Option<u64>,
  pub output_tokens: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub input_image_tokens: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub input_text_tokens: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub output_image_tokens: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub output_text_tokens: Option<u64>,
  pub cached_tokens: Option<u64>,
  pub total_tokens: Option<u64>,
}

#[cfg(unix)]
pub(crate) fn worker_socket_path(dir: &std::path::Path, worker_id: &str) -> anyhow::Result<std::path::PathBuf> {
  anyhow::ensure!(
    worker_id.len() == 32 && worker_id.bytes().all(|b| b.is_ascii_hexdigit()),
    "invalid gateway worker ID"
  );
  Ok(dir.join(format!("w-{worker_id}.sock")))
}

#[cfg(unix)]
const MAX_RESPONSE_BYTES: usize = 512 * 1024;

/// Read one registered worker without starting a gateway or creating a runtime directory.
/// An older worker may reject the request. The caller can still use runtime status.
#[cfg(unix)]
pub async fn worker_progress(config_path: &std::path::Path, worker_id: &str) -> anyhow::Result<Vec<RequestProgress>> {
  use anyhow::Context;
  use http_body_util::{BodyExt, Empty, Limited};
  use hyper::body::Bytes;
  use hyper_util::rt::TokioIo;
  use std::os::unix::fs::FileTypeExt;
  use std::time::Duration;
  use tokio::net::UnixStream;

  let dir = crate::supervision::existing_runtime_dir(config_path)?;
  let path = worker_socket_path(&dir, worker_id)?;
  tokio::time::timeout(Duration::from_secs(1), async {
    anyhow::ensure!(
      tokio::fs::symlink_metadata(&path).await?.file_type().is_socket(),
      "invalid worker socket path"
    );
    let stream = UnixStream::connect(path).await?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    // Dropping the set also stops the connection if a read times out or is cancelled.
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(connection);
    let request = hyper::Request::get("/_tokn/progress")
      .header(hyper::header::HOST, "localhost")
      .body(Empty::<Bytes>::new())?;
    let response = sender.send_request(request).await?;
    anyhow::ensure!(
      response.status() == hyper::StatusCode::OK,
      "worker progress unavailable"
    );
    let body = Limited::new(response.into_body(), MAX_RESPONSE_BYTES)
      .collect()
      .await
      .map_err(anyhow::Error::from_boxed)?
      .to_bytes();
    Ok(serde_json::from_slice(&body)?)
  })
  .await
  .context("worker progress timed out")?
}
