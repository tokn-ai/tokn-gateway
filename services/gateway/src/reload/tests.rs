use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokn_router::v2::ReloadReport;

fn fixture() -> (tempfile::TempDir, PathBuf, ConfigWatch) {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("config.toml");
  fs::write(&path, "initial").unwrap();
  let config = path.clone();
  let watch = ConfigWatch::new(move || Ok(vec![config.clone()])).unwrap();
  (dir, path, watch)
}

fn reloader(
  outcome: impl Fn(usize) -> Result<(), ReloadError> + Send + Sync + 'static,
) -> (AdminReloader, Arc<AtomicUsize>) {
  let count = Arc::new(AtomicUsize::new(0));
  let calls = count.clone();
  let reload = AdminReloader::new(move || {
    let attempt = calls.fetch_add(1, Ordering::SeqCst) + 1;
    let result = outcome(attempt);
    async move {
      result?;
      Ok(ReloadReport {
        status: "reloaded",
        generation: attempt as u64 + 1,
        accounts: 0,
      })
    }
  });
  (reload, count)
}

#[tokio::test]
async fn coalesces_writes_and_ignores_identical_replacements() {
  let (_dir, path, mut watch) = fixture();
  let (reload, calls) = reloader(|_| Ok(()));
  fs::write(&path, "temporary").unwrap();
  watch.poll(&reload).await;
  fs::write(&path, "final").unwrap();
  watch.poll(&reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 0);
  watch.poll(&reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 1);
  fs::write(&path, "final").unwrap();
  watch.poll(&reload).await;
  watch.poll(&reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn detects_same_size_replacements_with_the_original_modification_time() {
  use std::io::Write;

  let (dir, path, mut watch) = fixture();
  let (reload, calls) = reloader(|_| Ok(()));
  let original = fs::metadata(&path).unwrap();
  let mut replacement = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
  replacement.write_all(b"changed").unwrap();
  replacement
    .as_file()
    .set_modified(original.modified().unwrap())
    .unwrap();
  drop(replacement.persist(&path).unwrap());
  let replaced = fs::metadata(&path).unwrap();
  assert_eq!(replaced.len(), original.len());
  assert_eq!(replaced.modified().unwrap(), original.modified().unwrap());
  assert_eq!(watch.status().await, ConfigStatus::Pending);
  watch.poll(&reload).await;
  watch.poll(&reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 1);
  assert_eq!(watch.status().await, ConfigStatus::Current);
}

#[tokio::test]
async fn retries_conflicts_but_keeps_rejected_edits_out_of_the_active_generation() {
  let (_dir, path, mut watch) = fixture();
  let (reload, calls) = reloader(|attempt| match attempt {
    1 => Err(ReloadError::Invalid("invalid".into())),
    2 => Err(ReloadError::RestartRequired("listener".into())),
    3 => Err(ReloadError::Conflict("no worker yet".into())),
    _ => Ok(()),
  });
  for (contents, expected, status) in [
    ("invalid document", 1, ConfigStatus::Invalid),
    ("restart", 2, ConfigStatus::RestartRequired),
    ("initial", 2, ConfigStatus::Current),
  ] {
    fs::write(&path, contents).unwrap();
    for _ in 0..4 {
      watch.poll(&reload).await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), expected);
    assert_eq!(watch.status().await, status);
  }
  fs::write(&path, "ready").unwrap();
  assert_eq!(watch.status().await, ConfigStatus::Pending);
  // Checking status from the page must not advance the two-sample debounce.
  assert_eq!(watch.poll(&reload).await, POLL);
  assert_eq!(watch.poll(&reload).await, RETRY);
  assert_eq!(watch.status().await, ConfigStatus::WaitingForWorker);
  assert_eq!(watch.poll(&reload).await, POLL);
  assert_eq!(watch.status().await, ConfigStatus::Current);
  watch.poll(&reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn concurrent_control_reads_do_not_announce_a_spurious_reload() {
  let (_dir, _path, watch) = fixture();
  let (reload, calls) = reloader(|_| Ok(()));
  let reloads = Reloads::new(reload, Some(watch));
  let statuses = futures::future::join_all((0..12).map(|_| reloads.control_status())).await;
  assert!(statuses.iter().all(|status| *status == ConfigStatus::Current));
  assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn explicit_reload_consumes_a_pending_edit_but_not_a_later_one() {
  let (_dir, path, watch) = fixture();
  let (reload, calls) = reloader(|_| Ok(()));
  let reloads = Reloads::new(reload, Some(watch));
  fs::write(&path, "edit").unwrap();
  reloads.watch.lock().await.as_mut().unwrap().poll(&reloads.reload).await;
  reloads.manual().reload().await.unwrap();
  let mut guard = reloads.watch.lock().await;
  let watch = guard.as_mut().unwrap();
  watch.poll(&reloads.reload).await;
  watch.poll(&reloads.reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 1);
  fs::write(&path, "next edit").unwrap();
  watch.poll(&reloads.reload).await;
  watch.poll(&reloads.reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn only_a_published_first_worker_consumes_a_pending_edit() {
  let (_dir, path, watch) = fixture();
  let (reload, calls) = reloader(|_| unreachable!("a consumed edit should not trigger another reload"));
  let reloads = Reloads::new(reload, Some(watch));
  let (join, attempts) = reloader(|attempt| match attempt {
    1 => Err(ReloadError::Conflict("worker uses another config".into())),
    2 => Err(ReloadError::ActivationUnconfirmed { generation: 2 }),
    _ => Ok(()),
  });
  assert!(!reloads.register_pending(join.reload()).await);
  assert_eq!(attempts.load(Ordering::SeqCst), 0);
  fs::write(&path, "new profile").unwrap();
  assert!(!reloads.register_pending(join.reload()).await);
  assert!(reloads.register_pending(join.reload()).await);
  assert!(!reloads.register_pending(join.reload()).await);
  assert_eq!(attempts.load(Ordering::SeqCst), 2);
  let mut guard = reloads.watch.lock().await;
  let watch = guard.as_mut().unwrap();
  watch.poll(&reloads.reload).await;
  watch.poll(&reloads.reload).await;
  assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_unconfirmed_publication_is_not_replayed_and_racing_edits_are_seen() {
  let (_dir, path, mut watch) = fixture();
  fs::write(&path, "first edit").unwrap();
  let concurrent = path.clone();
  let (reload, calls) = reloader(move |attempt| {
    if attempt == 1 {
      return Err(ReloadError::ActivationUnconfirmed { generation: 2 });
    }
    if attempt == 2 {
      fs::write(&concurrent, "newer edit while reloading").unwrap();
    }
    Ok(())
  });
  for _ in 0..4 {
    watch.poll(&reload).await;
  }
  assert_eq!(calls.load(Ordering::SeqCst), 1);
  assert_eq!(watch.status().await, ConfigStatus::Unconfirmed);
  fs::write(&path, "second edit").unwrap();
  for _ in 0..4 {
    watch.poll(&reload).await;
  }
  assert_eq!(calls.load(Ordering::SeqCst), 3);
  assert_eq!(watch.status().await, ConfigStatus::Current);
}
