//! Read-only frontend discovery, usable without linking the router into a monitor.
//! The caller chooses which worker fields it needs from the status report.

use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::ErrorKind;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

const MESSAGE_LIMIT: u64 = 64 * 1024;

pub fn control_socket_path(dir: &Path) -> PathBuf {
  dir.join("frontend.sock")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeStatus<W> {
  pub frontend_pid: u32,
  pub main_worker_id: Option<String>,
  pub workers: Vec<W>,
}

#[derive(Serialize)]
#[serde(tag = "command", rename_all = "snake_case")]
enum StatusRequest {
  RuntimeStatus,
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum StatusReply<W> {
  RuntimeStatus { report: RuntimeStatus<W> },
}

pub(crate) async fn write_message<T: Serialize>(stream: &mut UnixStream, message: &T) -> Result<()> {
  let mut bytes = serde_json::to_vec(message)?;
  anyhow::ensure!(bytes.len() < MESSAGE_LIMIT as usize, "control message exceeds limit");
  bytes.push(b'\n');
  stream.write_all(&bytes).await?;
  Ok(())
}

pub(crate) async fn read_message<T: DeserializeOwned>(stream: &mut BufReader<UnixStream>) -> Result<T> {
  read_buffered_message(stream, &mut Vec::new()).await
}

pub(crate) async fn read_buffered_message<T: DeserializeOwned>(
  stream: &mut BufReader<UnixStream>,
  bytes: &mut Vec<u8>,
) -> Result<T> {
  let remaining = MESSAGE_LIMIT.saturating_sub(bytes.len() as u64);
  let read = stream.take(remaining + 1).read_until(b'\n', bytes).await?;
  anyhow::ensure!(read > 0, "frontend control connection closed");
  anyhow::ensure!(
    bytes.len() as u64 <= MESSAGE_LIMIT && bytes.last() == Some(&b'\n'),
    "invalid control message length"
  );
  let message = serde_json::from_slice(bytes)?;
  bytes.clear();
  Ok(message)
}

/// Read the frontend and worker state without loading configuration or creating runtime files.
pub async fn runtime_status<W: DeserializeOwned>(config_path: &Path) -> Result<Option<RuntimeStatus<W>>> {
  let Some(dir) = crate::supervision::find_runtime_dir(config_path).context("locate the frontend runtime directory")?
  else {
    return Ok(None);
  };
  read_runtime_status(&control_socket_path(&dir)).await
}

pub(crate) async fn read_runtime_status<W: DeserializeOwned>(path: &Path) -> Result<Option<RuntimeStatus<W>>> {
  let metadata = match tokio::fs::symlink_metadata(path).await {
    Ok(metadata) => metadata,
    Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
    Err(error) => return Err(error).context("inspect the frontend control socket"),
  };
  anyhow::ensure!(
    metadata.file_type().is_socket(),
    "frontend control path is not a Unix socket"
  );

  tokio::time::timeout(Duration::from_secs(2), async {
    let mut stream = UnixStream::connect(path)
      .await
      .context("connect to the frontend control socket")?;
    let peer = stream
      .peer_cred()
      .context("identify the frontend control socket peer")?;
    write_message(&mut stream, &StatusRequest::RuntimeStatus).await?;
    let StatusReply::RuntimeStatus { report } = read_message(&mut BufReader::new(stream))
      .await
      .context("read the frontend runtime status")?;
    anyhow::ensure!(
      report.frontend_pid > 0
        && peer
          .pid()
          .is_none_or(|pid| u32::try_from(pid) == Ok(report.frontend_pid)),
      "frontend runtime status PID does not match its control socket peer"
    );
    Ok(Some(report))
  })
  .await
  .context("frontend runtime status timed out")?
}
