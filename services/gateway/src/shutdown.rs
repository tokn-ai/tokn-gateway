use anyhow::Result;
use std::time::Duration;
use tokio::time::{timeout_at, Instant};
use tokn_core::event::EventBus;
use tokn_maintenance::ArchiveRuntime;

const STALL_LIMIT: Duration = Duration::from_secs(30);

/// A writer completing a batch renews the stall deadline. The absolute
/// deadline still applies if one busy handler masks a stuck sibling.
struct DrainDeadline {
  stall_limit: Duration,
  stalled_at: Instant,
  expires_at: Instant,
  processed: u64,
}

impl DrainDeadline {
  fn new(start: Instant, stall_limit: Duration, total_limit: Duration, processed: u64) -> Self {
    Self {
      stall_limit,
      stalled_at: start + stall_limit,
      expires_at: start + total_limit,
      processed,
    }
  }

  fn next_check(&mut self, now: Instant, processed: u64) -> Result<Instant, &'static str> {
    if now >= self.expires_at {
      return Err("overall drain limit reached");
    }
    if processed > self.processed {
      self.processed = processed;
      self.stalled_at = now + self.stall_limit;
    }
    if now >= self.stalled_at {
      return Err("no writer progress");
    }
    Ok((now + Duration::from_secs(1)).min(self.stalled_at).min(self.expires_at))
  }
}

/// Called after every listener has stopped and its connection tasks have been
/// joined. A stuck finalizer or writer must not hang process termination.
pub async fn finish_events(events: &EventBus, archive: Option<ArchiveRuntime>) -> Result<()> {
  finish_events_with_limits(events, archive, STALL_LIMIT, crate::PERSISTENCE_DRAIN_LIMIT).await
}

async fn finish_events_with_limits(
  events: &EventBus,
  archive: Option<ArchiveRuntime>,
  stall_limit: Duration,
  total_limit: Duration,
) -> Result<()> {
  let mut deadline = DrainDeadline::new(Instant::now(), stall_limit, total_limit, events.persistence_progress());
  let cleanup = async {
    tokio::join!(events.shutdown(), async {
      if let Some(archive) = archive {
        archive.shutdown().await;
      }
    });
  };
  // Re-poll the same shutdown future. Restarting it would lose the outstanding
  // worker acknowledgements and send duplicate shutdown notifications.
  tokio::pin!(cleanup);
  let pending = || events.persistence_status().map_or(0, |status| status.queue_depth);
  loop {
    let next = deadline
      .next_check(Instant::now(), events.persistence_progress())
      .map_err(|reason| {
        let queue_depth = pending();
        tracing::error!(
          reason,
          queue_depth,
          "shutdown persistence cleanup timed out; queued records may be incomplete"
        );
        anyhow::anyhow!("shutdown persistence cleanup timed out ({reason}, queue depth {queue_depth})")
      })?;
    if timeout_at(next, cleanup.as_mut()).await.is_ok() {
      break;
    }
  }
  let queue_depth = pending();
  anyhow::ensure!(
    !events.persistence_rejected(),
    "persistence stopped before accepting all events"
  );
  anyhow::ensure!(
    queue_depth == 0,
    "persistence writer exited with queue depth {queue_depth}"
  );
  tracing::info!("shutdown persistence cleanup complete");
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Arc;
  use tokn_core::event::EventHandler;

  #[tokio::test]
  async fn cleanup_waits_for_handler_flush() {
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Handler(Arc<AtomicBool>);
    impl EventHandler for Handler {
      fn handle(&mut self, _: &tokn_core::event::Event) {}
      fn flush(&mut self) {
        self.0.store(true, Ordering::SeqCst);
      }
    }
    let flushed = Arc::new(AtomicBool::new(false));
    let events = EventBus::new(16);
    let worker = tokn_core::event::spawn_event_loop(events.subscribe(), vec![Box::new(Handler(flushed.clone()))]);
    finish_events(&events, None).await.unwrap();
    assert!(flushed.load(Ordering::SeqCst));
    worker.join().unwrap();
  }

  #[tokio::test]
  async fn cleanup_reports_stalled_finalizers_instead_of_waiting_forever() {
    let events = EventBus::new(16);
    let _finalizer = events.begin_finalizer();
    let error = finish_events_with_limits(&events, None, Duration::from_millis(20), Duration::from_secs(5))
      .await
      .unwrap_err();
    assert!(error.to_string().contains("no writer progress"));
  }

  #[tokio::test]
  async fn stalled_writer_reports_the_unfinished_batch() {
    use std::sync::mpsc;
    use tokn_core::request_event::{RequestEvent, RequestEventPayload, StageEvent};

    struct StalledWriter(mpsc::Receiver<()>);
    impl EventHandler for StalledWriter {
      fn handle(&mut self, _: &tokn_core::event::Event) {
        let _ = self.0.recv_timeout(Duration::from_secs(5));
      }
    }
    let (release, wait) = mpsc::channel();
    let events = EventBus::with_persistence(2, vec![Box::new(StalledWriter(wait))], Default::default());
    events.emit_request(RequestEvent {
      request_id: "shutdown-test".into(),
      attempt: 0,
      ts: 0,
      payload: RequestEventPayload::Stage(StageEvent::Completed {
        success: true,
        attempts: 1,
      }),
    });
    let error = finish_events_with_limits(&events, None, Duration::from_millis(20), Duration::from_secs(5))
      .await
      .unwrap_err();
    drop(release);
    assert!(error.to_string().contains("queue depth 1"));
  }

  #[test]
  fn slow_progress_renews_the_stall_deadline_until_writes_stop() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut drain = DrainDeadline::new(start, Duration::from_millis(30), Duration::from_millis(120), 7);
    assert_eq!(drain.next_check(at(0), 7), Ok(at(30)));
    assert_eq!(drain.next_check(at(25), 8), Ok(at(55)));
    assert_eq!(drain.next_check(at(50), 10), Ok(at(80)));
    assert_eq!(drain.next_check(at(79), 10), Ok(at(80)));
    assert_eq!(drain.next_check(at(80), 10), Err("no writer progress"));
  }

  #[test]
  fn steady_progress_cannot_extend_the_overall_drain_limit() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut drain = DrainDeadline::new(start, Duration::from_millis(30), Duration::from_millis(120), 0);
    for n in 1..=5 {
      let next = drain.next_check(at(n * 20), n).unwrap();
      assert_eq!(next, at((n * 20 + 30).min(120)));
    }
    assert_eq!(drain.next_check(at(120), 6), Err("overall drain limit reached"));
  }
}
