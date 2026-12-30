//! Watch the listener owner's configuration and credentials. Workers only
//! prepare generations requested by the frontend, never independently.
use anyhow::{Context, Result};
use axum::{Extension, Router};
use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokn_router::v2::{AdminReloader, ReloadError, ReloadReport};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigStatus {
  Current,
  Pending,
  WaitingForWorker,
  Invalid,
  RestartRequired,
  Unreadable,
  Unconfirmed,
}

const POLL: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(3);

type Revision = Vec<(PathBuf, String)>;
type Probe = Arc<dyn Fn() -> Result<Revision> + Send + Sync>;

#[derive(PartialEq, Eq)]
struct Stamp {
  modified: SystemTime,
  length: u64,
  #[cfg(unix)]
  inode: u64,
  #[cfg(unix)]
  changed: (i64, i64),
}

impl Stamp {
  fn read(meta: &fs::Metadata) -> std::io::Result<Self> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(Self {
      modified: meta.modified()?,
      length: meta.len(),
      #[cfg(unix)]
      inode: meta.ino(),
      #[cfg(unix)]
      changed: (meta.ctime(), meta.ctime_nsec()),
    })
  }
}

/// Capture before the initial load so changes during startup are observed.
/// Re-discover paths on each poll to handle atomic replacements and new shards.
pub struct ConfigWatch {
  probe: Probe,
  applied: Revision,
  change: Change,
  unconfirmed: bool,
  control_page: Option<Router>,
}

#[derive(PartialEq, Eq)]
enum Change {
  None,
  Checking(Revision),
  Deferred(Revision),
  Rejected(Revision, ConfigStatus),
  Unreadable,
}

impl ConfigWatch {
  pub fn new(paths: impl Fn() -> Result<Vec<PathBuf>> + Send + Sync + 'static) -> Result<Self> {
    // Retain neither file contents nor credentials.
    let cache = Mutex::new(BTreeMap::<PathBuf, (Stamp, String)>::new());
    let probe: Probe = Arc::new(move || {
      let mut cache = cache.lock().expect("configuration stamp cache");
      let mut next = BTreeMap::new();
      for path in paths()? {
        let metadata = match fs::metadata(&path) {
          Ok(meta) => meta,
          Err(err) if err.kind() == ErrorKind::NotFound => continue,
          Err(err) => return Err(err.into()),
        };
        anyhow::ensure!(metadata.is_file(), "configuration input is not a regular file");
        let stamp = Stamp::read(&metadata)?;
        let digest = match cache.remove(&path) {
          // Without the Unix inode and change time, a same-size replacement
          // can retain every field in the stamp. Read its contents again.
          Some((previous, digest)) if cfg!(unix) && stamp == previous => digest,
          _ => tokn_core::util::digest::sha256_hex(&fs::read(&path)?),
        };
        next.insert(path, (stamp, digest));
      }
      *cache = next;
      Ok(
        cache
          .iter()
          .map(|(path, (_, digest))| (path.clone(), digest.clone()))
          .collect(),
      )
    });
    let applied = probe().context("inspect configuration and credential sources")?;
    Ok(Self {
      probe,
      applied,
      change: Change::None,
      unconfirmed: false,
      control_page: None,
    })
  }

  /// Install browser routes on the API listeners owned by this watcher.
  pub fn with_control_page(mut self, page: Router) -> Self {
    self.control_page = Some(page);
    self
  }

  async fn status(&self) -> ConfigStatus {
    // A save can precede the next poll. Inspect without advancing debounce
    // or reporting that a saved change has already reached the worker.
    let Ok(current) = self.inspect().await else {
      return ConfigStatus::Unreadable;
    };
    if current == self.applied {
      return if self.unconfirmed {
        ConfigStatus::Unconfirmed
      } else {
        ConfigStatus::Current
      };
    }
    match &self.change {
      Change::Deferred(previous) if *previous == current => ConfigStatus::WaitingForWorker,
      Change::Rejected(previous, reason) if *previous == current => *reason,
      _ => ConfigStatus::Pending,
    }
  }

  async fn inspect(&self) -> Result<Revision> {
    let probe = self.probe.clone();
    tokio::task::spawn_blocking(move || probe()).await?
  }

  fn published(&mut self, revision: Revision, unconfirmed: bool) {
    self.applied = revision;
    self.change = Change::None;
    self.unconfirmed = unconfirmed;
  }

  fn record_publication(
    &mut self,
    revision: &Revision,
    result: Result<ReloadReport, ReloadError>,
  ) -> Result<(), ReloadError> {
    let unconfirmed = result.is_err();
    match result {
      Ok(report) => tracing::info!(
        generation = report.generation,
        accounts = report.accounts,
        "automatically reloaded gateway configuration"
      ),
      Err(ReloadError::ActivationUnconfirmed { generation }) => tracing::warn!(
        generation,
        "automatic reload published but worker activation was not confirmed"
      ),
      Err(error) => return Err(error),
    }
    self.published(revision.clone(), unconfirmed);
    Ok(())
  }

  async fn poll(&mut self, reload: &AdminReloader) -> Duration {
    let Ok(current) = self.inspect().await else {
      if self.change != Change::Unreadable {
        tracing::warn!("could not inspect configuration or credential files, will retry");
      }
      self.change = Change::Unreadable;
      return POLL;
    };
    if current == self.applied {
      self.change = Change::None;
      return POLL;
    }

    // Require two equal samples to coalesce editor saves and multi-file writes.
    let retry = match &self.change {
      Change::Checking(previous) if previous == &current => false,
      Change::Deferred(previous) if previous == &current => true,
      Change::Rejected(previous, _) if previous == &current => return POLL,
      _ => {
        self.change = Change::Checking(current);
        return POLL;
      }
    };
    match self.record_publication(&current, reload.reload().await) {
      Ok(()) => {}
      Err(ReloadError::Conflict(_)) => {
        if !retry {
          tracing::warn!("automatic reload deferred until a compatible worker is available");
        }
        self.change = Change::Deferred(current);
        return RETRY;
      }
      Err(ReloadError::RestartRequired(_)) => {
        self.change = Change::Rejected(current, ConfigStatus::RestartRequired);
        tracing::warn!("configuration change requires a gateway restart, keeping the running configuration");
      }
      Err(_) => {
        // Decode errors can contain source lines with secrets.
        self.change = Change::Rejected(current, ConfigStatus::Invalid);
        tracing::warn!(
          "automatic reload rejected invalid configuration or credentials, keeping the running configuration"
        );
      }
    }
    POLL
  }
}

/// Listener-scoped access to the same coordinator used by the file watcher.
#[derive(Clone)]
pub struct ConfigUpdates(Arc<Reloads>);

impl ConfigUpdates {
  pub async fn status(&self) -> ConfigStatus {
    self.0.control_status().await
  }

  pub async fn reload(&self) -> Result<ReloadReport, ReloadError> {
    self.0.reload_now().await
  }
}

/// Serialize candidate loading and publication across all entry points.
pub(crate) struct Reloads {
  reload: AdminReloader,
  watch: tokio::sync::Mutex<Option<ConfigWatch>>,
}

impl Reloads {
  pub fn new(reload: AdminReloader, watch: Option<ConfigWatch>) -> Arc<Self> {
    Arc::new(Self {
      reload,
      watch: tokio::sync::Mutex::new(watch),
    })
  }

  pub async fn control_page(self: &Arc<Self>) -> Option<Router> {
    // Take the routes before installing the handle so the watcher cannot
    // keep its own reload coordinator alive through the router.
    let page = self.watch.lock().await.as_mut()?.control_page.take()?;
    Some(page.layer(Extension(ConfigUpdates(self.clone()))))
  }

  async fn control_status(&self) -> ConfigStatus {
    // A concurrent file inspection (including another tab) is not evidence
    // of a reload. Allow one poll interval for ordinary reads to finish,
    // while keeping the UI responsive during long worker preparations.
    let Ok(watch) = tokio::time::timeout(POLL, self.watch.lock()).await else {
      return ConfigStatus::Pending;
    };
    match watch.as_ref() {
      Some(watch) => watch.status().await,
      None => ConfigStatus::Unreadable,
    }
  }

  pub fn manual(self: &Arc<Self>) -> AdminReloader {
    let owner = self.clone();
    AdminReloader::new(move || {
      let owner = owner.clone();
      async move { owner.reload_now().await }
    })
  }

  pub async fn reload_now(&self) -> Result<ReloadReport, ReloadError> {
    let mut watch = self.watch.lock().await;
    let Some(watch) = watch.as_mut() else {
      return self.reload.reload().await;
    };
    // Mark only the pre-load snapshot. An edit racing publication must
    // still be eligible for a subsequent automatic reload.
    let before = watch.inspect().await;
    let result = self.reload.reload().await;
    if matches!(result, Ok(_) | Err(ReloadError::ActivationUnconfirmed { .. })) {
      if let Ok(before) = before {
        watch.published(before, result.is_err());
      }
    }
    result
  }

  /// A new worker may already use a saved policy before the next poll.
  /// Never retry an unrelated registration failure against unchanged files.
  #[cfg(unix)]
  pub async fn register_pending(&self, register: impl Future<Output = Result<ReloadReport, ReloadError>>) -> bool {
    let mut guard = self.watch.lock().await;
    let Some(watch) = guard.as_mut() else { return false };
    let Ok(current) = watch.inspect().await else {
      return false;
    };
    if current == watch.applied {
      return false;
    }
    // Failure here is specific to this worker. Leave the pending revision
    // eligible for a later registration or an automatic retry.
    watch.record_publication(&current, register.await).is_ok()
  }

  pub async fn until<T>(&self, shutdown: impl Future<Output = T>) -> T {
    let monitor = async {
      let mut delay = POLL;
      loop {
        tokio::time::sleep(delay).await;
        let mut watch = self.watch.lock().await;
        let Some(watch) = watch.as_mut() else { break };
        delay = watch.poll(&self.reload).await;
      }
    };
    tokio::pin!(shutdown);
    tokio::select! {
      biased;
      result = &mut shutdown => result,
      _ = monitor => shutdown.await,
    }
  }
}
