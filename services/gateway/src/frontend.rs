//! Long-lived frontend coordinator for public listeners, worker control and live configuration.
use crate::control::{control_socket_path, ControlHost};
use crate::reload::{ConfigWatch, Reloads};
use crate::runtime::{listener_bind, load_access_store, BindOptions};
use crate::supervision::{FrontendOwner, ParentLease};
use anyhow::{Context, Result};
use serde::Serialize;
use std::future::Future;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::UnixListener;
use tokio::sync::watch;
use tokn_config::v2::{CompiledConfig, PersistencePlan};
use tokn_core::event::EventBus;
use tokn_maintenance::ArchiveEventHandler;
use tokn_router::frontend::{BoundFrontend, FrontendReloadHandle};
use tokn_router::ipc::{WorkerEndpoint, WorkerPool};
use tokn_router::routing::RolloutPolicy;
use tokn_router::v2::{AdminReloader, ReloadError, ReloadReport};

struct OwnedSocket {
  path: PathBuf,
  device: u64,
  inode: u64,
}
impl Drop for OwnedSocket {
  fn drop(&mut self) {
    if let Ok(metadata) = std::fs::symlink_metadata(&self.path) {
      if metadata.dev() == self.device && metadata.ino() == self.inode {
        let _ = std::fs::remove_file(&self.path);
      }
    }
  }
}

pub(super) struct FrontendSource {
  pub pool: Arc<WorkerPool>,
  handle: FrontendReloadHandle,
  candidate: Box<dyn Fn() -> Result<(CompiledConfig, String), ReloadError> + Send + Sync>,
}

impl FrontendSource {
  pub fn new(
    pool: Arc<WorkerPool>,
    handle: FrontendReloadHandle,
    candidate: impl Fn() -> Result<(CompiledConfig, String), ReloadError> + Send + Sync + 'static,
  ) -> Arc<Self> {
    Arc::new(Self {
      pool,
      handle,
      candidate: Box::new(candidate),
    })
  }

  async fn reload(self: Arc<Self>, joining: Option<WorkerEndpoint>) -> Result<ReloadReport, ReloadError> {
    let source = self.clone();
    let (compiled, revision) = tokio::task::spawn_blocking(move || (source.candidate)())
      .await
      .map_err(|error| ReloadError::Invalid(error.to_string()))??;
    let (plan, service) = compiled.into_parts();
    match joining {
      Some(worker) => {
        self
          .pool
          .register_and_reload(worker, &self.handle, plan, &service, &revision)
          .await
      }
      None => self.pool.reload(&self.handle, plan, &service, &revision).await,
    }
  }

  pub async fn register(self: &Arc<Self>, worker: WorkerEndpoint, reloads: &Reloads) -> Result<()> {
    let Err(error) = self.pool.register(worker.clone()).await else {
      return Ok(());
    };
    // A profile can change between binding the frontend and starting a worker.
    // Neither side can reload alone. Try coordinated preparation only if the
    // pool is still empty and the frontend's own inputs have changed.
    if self.pool.routing_snapshot().workers.is_empty()
      && reloads.register_pending(self.clone().reload(Some(worker))).await
    {
      return Ok(());
    }
    Err(error)
  }
}

/// Owns public listeners and the private control socket in one process.
pub struct Gateway {
  frontend: BoundFrontend,
  source: Arc<FrontendSource>,
  listener: UnixListener,
  socket: OwnedSocket,
  owner: Option<Arc<FrontendOwner>>,
  lease: Option<ParentLease>,
  persistence: PersistencePlan,
  events: Arc<EventBus>,
  reloads: Arc<Reloads>,
}

impl Gateway {
  /// Configuration and credentials are resolved by the caller; the gateway coordinates replacement with the worker.
  pub async fn bind(
    directory: &Path,
    compiled: CompiledConfig,
    bind: BindOptions,
    watch: ConfigWatch,
    candidate: impl Fn() -> Result<(CompiledConfig, String), ReloadError> + Send + Sync + 'static,
  ) -> Result<Self> {
    let (plan, service) = compiled.into_parts();
    let needs_access = plan
      .listeners()
      .values()
      .any(|listener| listener.client_auth() == tokn_policy::ClientAuthPlan::LocalKeys);
    let access = load_access_store(needs_access)?;
    let bind_override = if bind.host.is_some() || bind.port.is_some() {
      anyhow::ensure!(
        plan.listeners().len() == 1,
        "--host and --port can only override a config with exactly one listener"
      );
      let listener = plan.listeners().values().next().context("missing listener")?;
      Some(listener_bind(listener.bind(), listener.client_auth(), &bind)?)
    } else {
      None
    };
    let path = control_socket_path(directory);
    let lease = ParentLease::from_stdin()?;
    let owner = lease
      .as_ref()
      .map(|_| FrontendOwner::for_launch().map(Arc::new))
      .transpose()?;
    let persistence = service.persistence().clone();
    let events = Arc::new(crate::ingress::events(&persistence)?);
    let pool = Arc::new(WorkerPool::empty(&plan)?);
    let mut frontend =
      tokn_router::frontend::Frontend::new_with_events(plan, service, access, pool.dispatcher(), events.clone())?;
    if let Some(bind) = bind_override {
      frontend = frontend.with_bind_override(bind)?;
    }
    let source = FrontendSource::new(pool.clone(), frontend.reload_handle(), candidate);
    let coordinator = source.clone();
    let reloader = AdminReloader::new(move || coordinator.clone().reload(None));
    let reloads = Reloads::new(reloader, Some(watch));
    let mut frontend = frontend
      .with_routing_control(pool.clone())
      .with_admin_reloader(reloads.manual());
    if let Some(page) = reloads.control_page().await {
      frontend = frontend.with_control_page(page);
    }
    let frontend = frontend.bind().await?;
    let listener = UnixListener::bind(&path).with_context(|| {
      format!(
        "bind frontend control socket {}; another frontend may already be running",
        path.display()
      )
    })?;
    let metadata = std::fs::symlink_metadata(&path)?;
    let socket = OwnedSocket {
      path: path.clone(),
      device: metadata.dev(),
      inode: metadata.ino(),
    };
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(Self {
      frontend,
      source,
      listener,
      socket,
      owner,
      lease,
      persistence,
      events,
      reloads,
    })
  }

  /// Start retention only after binding succeeds. Advertise the actual maintained directory to workers.
  pub async fn serve(
    self,
    settings: impl Serialize,
    default_rollout: RolloutPolicy,
    maintenance_handlers: Vec<Box<dyn ArchiveEventHandler>>,
    shutdown: impl Future<Output = std::io::Result<()>> + Send,
  ) -> Result<()> {
    let (directory, maintenance) =
      tokn_maintenance::start_v2_maintenance(&self.persistence, maintenance_handlers)?.unzip();
    let events = self.events.clone();
    let result = self.serve_bound(settings, default_rollout, directory, shutdown).await;
    let cleanup = crate::finish_events(&events, maintenance).await;
    result.and(cleanup)
  }

  /// Advertise the original serving settings for replacement workers, and drain both listeners on shutdown.
  async fn serve_bound(
    self,
    settings: impl Serialize,
    default_rollout: RolloutPolicy,
    maintenance_requests_dir: Option<PathBuf>,
    shutdown: impl Future<Output = std::io::Result<()>> + Send,
  ) -> Result<()> {
    let (stop_public, mut public_shutdown) = watch::channel(false);
    let (stop_workers, worker_shutdown) = watch::channel(false);
    let host = ControlHost::new(
      settings,
      self.source,
      self.owner.clone(),
      default_rollout,
      maintenance_requests_dir,
      self.reloads.clone(),
    )?;
    let control = host.serve(self.listener, worker_shutdown);
    let events = self.events;
    let public = self.frontend.serve(async move {
      let _ = public_shutdown.changed().await;
      events.begin_drain(tokn_router::server::SHUTDOWN_GRACE_PERIOD);
    });
    let released = async {
      match (self.owner, self.lease) {
        (Some(owner), Some(lease)) => owner.released(lease).await,
        _ => std::future::pending().await,
      }
    };
    let stopping = async {
      tokio::select! { result = shutdown => result, result = released => result }
    };
    tokio::pin!(control, public);
    tracing::info!(control_socket = %self.socket.path.display(), "frontend starting; waiting for workers");
    tokio::select! {
      result = &mut public => { let _ = stop_workers.send(true); result.and(control.await) }
      result = &mut control => { let _ = stop_public.send(true); result.and(public.await) }
      result = self.reloads.until(stopping) => {
        // An admitted upload may still need its first worker assignment while
        // public listeners drain. Keep registered workers available until then.
        let _ = stop_public.send(true);
        let drained = public.await;
        let _ = stop_workers.send(true);
        result.map_err(anyhow::Error::from).and(drained).and(control.await)
      }
    }
  }
}
