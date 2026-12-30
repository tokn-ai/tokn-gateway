//! Read-only queries to the frontend and its registered workers.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokn_gateway::progress::{worker_progress, workers_persistence, PersistenceStatus};

pub type GatewayRuntime = tokn_gateway::status::RuntimeStatus<WorkerRuntime>;

#[derive(Serialize)]
pub struct LiveSnapshot {
  pub in_flight: u64,
  pub workers: usize,
  pub reporting: usize,
  pub oldest_pending_write_ms: Option<u64>,
  pub requests: Vec<tokn_gateway::progress::RequestProgress>,
}

#[derive(Deserialize, Serialize)]
pub struct WorkerRuntime {
  pub worker_id: String,
  pub version: Option<String>,
  pub state: WorkerState,
  pub weight: u32,
  pub in_flight: u64,
  #[serde(skip_deserializing)]
  pub persistence: Option<PersistenceStatus>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
  Current,
  Stale,
  Exiting,
}

pub async fn runtime_status(config_path: &Path, include_persistence: bool) -> Result<Option<GatewayRuntime>> {
  let mut runtime: Option<GatewayRuntime> = tokn_gateway::status::runtime_status(config_path).await?;
  // Configuration only needs frontend state to decide whether Apply is available.
  if let Some(runtime) = runtime.as_mut().filter(|_| include_persistence) {
    let mut statuses = workers_persistence(config_path, runtime.workers.iter().map(|w| w.worker_id.as_str())).await;
    for worker in &mut runtime.workers {
      worker.persistence = statuses.remove(&worker.worker_id);
    }
  }
  Ok(runtime)
}

pub async fn live_requests(config_path: PathBuf) -> Result<Option<LiveSnapshot>> {
  let Some(runtime) = runtime_status(&config_path, false).await? else {
    return Ok(None);
  };
  let (snapshot, statuses) = tokio::join!(
    live_progress(&config_path, &runtime.workers),
    workers_persistence(&config_path, runtime.workers.iter().map(|w| w.worker_id.as_str()))
  );
  let mut snapshot = snapshot?;
  snapshot.oldest_pending_write_ms = oldest_pending_write_ms(statuses.values());
  Ok(Some(snapshot))
}

fn oldest_pending_write_ms<'a>(statuses: impl Iterator<Item = &'a PersistenceStatus>) -> Option<u64> {
  statuses
    .filter(|status| status.queue_depth > 0)
    .map(|status| status.oldest_pending_ms)
    .max()
}

async fn live_progress(config_path: &Path, workers: &[WorkerRuntime]) -> Result<LiveSnapshot> {
  let mut snapshot = LiveSnapshot {
    in_flight: workers.iter().map(|worker| worker.in_flight).sum(),
    workers: workers.len(),
    reporting: 0,
    oldest_pending_write_ms: None,
    requests: Vec::new(),
  };
  let mut reads = tokio::task::JoinSet::new();
  for worker in workers {
    let path = config_path.to_owned();
    let id = worker.worker_id.clone();
    reads.spawn(async move { worker_progress(&path, &id).await });
  }
  // A retiring or older worker may not supply details. Keep its aggregate count
  // and the other workers' snapshots available during a rolling upgrade.
  while let Some(result) = reads.join_next().await {
    if let Ok(requests) = result? {
      snapshot.reporting += 1;
      snapshot.requests.extend(requests);
    }
  }
  Ok(snapshot)
}

#[cfg(test)]
mod tests {
  use super::*;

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
}
