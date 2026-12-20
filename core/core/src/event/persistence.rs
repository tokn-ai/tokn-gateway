//! Reliable delivery to the ordered SQLite writers. A lossy broadcast is
//! appropriate for observers, but skipping a Started event can orphan every
//! subsequent stage. Writers therefore receive events directly, before the
//! optional broadcast, with independent queues and a shared admission bound.

use super::{Event, EventHandler};
use crate::request_event::{RecordEvent, RequestEventPayload, StageEvent};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

const MAX_BUFFERED_BYTES: usize = 32 * 1024 * 1024;
const MAX_BATCH: usize = 32;
const COALESCE: Duration = Duration::from_millis(2);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PersistenceStatus {
  /// Number of events outstanding on the slowest writer, including its current batch.
  pub queue_depth: u64,
  pub oldest_pending_ms: u64,
  pub last_write_ms: Option<u64>,
  pub write_failures: u64,
  /// Requests already saved inline, awaiting background compression.
  pub pending_bodies: u64,
}

#[derive(Default)]
struct Counters {
  active: AtomicBool,
  last_write: AtomicU64,
  failures: AtomicU64,
  bodies: AtomicU64,
}

#[derive(Clone, Default)]
pub struct PersistenceMetrics(Arc<Counters>);

impl PersistenceMetrics {
  /// Only live writers have a supervisor that bounds a stalled shutdown.
  pub fn is_active(&self) -> bool {
    self.0.active.load(Relaxed)
  }

  pub fn write_finished(&self, elapsed: Duration) {
    // Reserve zero for "no completed write yet".
    self.0.last_write.store(millis(elapsed).saturating_add(1), Relaxed);
  }

  pub fn write_failed(&self) {
    self.0.failures.fetch_add(1, Relaxed);
  }

  pub fn body_queued(&self) {
    self.0.bodies.fetch_add(1, Relaxed);
  }

  pub fn body_finished(&self) {
    self.0.bodies.fetch_sub(1, Relaxed);
  }
}

fn millis(duration: Duration) -> u64 {
  duration.as_millis().try_into().unwrap_or(u64::MAX)
}

// The event count bounds metadata. Also account for byte buffers, so even
// a handful of large captures can apply pressure before the count limit.
// One oversize event is always admitted to an otherwise empty queue.
fn payload_bytes(event: &Event) -> usize {
  let Event::Requests(request) = event else { return 0 };
  match &request.payload {
    RequestEventPayload::Stage(StageEvent::Extract(s)) => s.raw_body.len().saturating_add(s.decoded_body.len()),
    RequestEventPayload::Stage(StageEvent::ConvertRequest(s)) => {
      s.upstream_wire_body.len().saturating_add(s.debug_outbound_body.len())
    }
    // Buffered responses may carry only a parsed JSON tree. Reserve a
    // conservative share without serializing it on the serving thread.
    RequestEventPayload::Stage(StageEvent::ConvertResponse(s)) if s.body.is_some() => MAX_BUFFERED_BYTES / 4,
    RequestEventPayload::Record(
      RecordEvent::UpstreamReq { body, .. }
      | RecordEvent::UpstreamBody { body, .. }
      | RecordEvent::ConvertedBody { body, .. },
    ) => body.len(),
    _ => 0,
  }
}

struct Item {
  event: Arc<Event>,
  admitted: Instant,
  bytes: usize,
}

#[derive(Default)]
struct Pending {
  waiting: VecDeque<Item>,
  oldest: Option<Instant>,
  processing: usize,
  bytes: usize,
  closed: bool,
  processed: u64,
  admission_deadline: Option<Instant>,
  rejected: bool,
}

impl Pending {
  fn len(&self) -> usize {
    self.waiting.len() + self.processing
  }
}

#[derive(Default)]
struct Queue {
  pending: Mutex<Pending>,
  ready: Condvar,
  space: Condvar,
}

impl Queue {
  fn close(&self) {
    self.pending.lock().unwrap().closed = true;
    self.ready.notify_all();
    self.space.notify_all();
  }

  fn push(&self, event: &Arc<Event>, bytes: usize, capacity: usize) -> bool {
    let full = |q: &mut Pending| {
      !q.closed && q.len() != 0 && (q.len() >= capacity || q.bytes.saturating_add(bytes) > MAX_BUFFERED_BYTES)
    };
    let mut q = self.pending.lock().unwrap();
    if full(&mut q) {
      drop(q);
      let wait = || {
        let mut q = self.pending.lock().unwrap();
        while full(&mut q) {
          if let Some(deadline) = q.admission_deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
              break;
            }
            q = self.space.wait_timeout(q, remaining).unwrap().0;
          } else {
            q = self.space.wait(q).unwrap();
          }
        }
        q
      };
      // Hand off this runtime worker while waiting for SQLite. Other tasks,
      // including the health endpoint, still need to run under saturation.
      q = if tokio::runtime::Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
      {
        tokio::task::block_in_place(wait)
      } else {
        wait()
      };
    }
    if q.closed || full(&mut q) {
      q.rejected = true;
      return false;
    }
    let admitted = Instant::now();
    q.oldest.get_or_insert(admitted);
    q.bytes += bytes;
    q.waiting.push_back(Item {
      event: event.clone(),
      admitted,
      bytes,
    });
    if q.waiting.len() == 1 || q.waiting.len() == MAX_BATCH {
      self.ready.notify_one();
    }
    true
  }

  fn run(&self, handler: &mut dyn EventHandler) {
    let mut batch = Vec::with_capacity(MAX_BATCH);
    loop {
      let mut q = self
        .ready
        .wait_while(self.pending.lock().unwrap(), |q| q.waiting.is_empty() && !q.closed)
        .unwrap();
      let Some(first) = q.waiting.front() else { break };
      let remaining = COALESCE.saturating_sub(first.admitted.elapsed());
      if !remaining.is_zero() {
        q = self
          .ready
          .wait_timeout_while(q, remaining, |q| !q.closed && q.waiting.len() < MAX_BATCH)
          .unwrap()
          .0;
      }
      let count = q.waiting.len().min(MAX_BATCH);
      q.processing = count;
      let mut bytes = 0;
      for item in q.waiting.drain(..count) {
        bytes += item.bytes;
        batch.push(item.event);
      }
      drop(q);
      handler.handle_batch(&batch);
      batch.clear();
      let mut q = self.pending.lock().unwrap();
      q.processing = 0;
      q.processed = q.processed.saturating_add(count as u64);
      q.bytes -= bytes;
      q.oldest = q.waiting.front().map(|item| item.admitted);
      self.space.notify_all();
    }
    handler.flush();
  }
}

// Wake blocked producers even if an individual handler panics.
struct CloseOnExit(Arc<Queue>);
impl Drop for CloseOnExit {
  fn drop(&mut self) {
    self.0.close();
  }
}

pub(super) struct Persistence {
  capacity: usize,
  queues: Vec<Arc<Queue>>,
  metrics: PersistenceMetrics,
  finished: Mutex<Vec<oneshot::Receiver<()>>>,
}

impl Persistence {
  pub(super) fn start(capacity: usize, handlers: Vec<Box<dyn EventHandler>>, metrics: PersistenceMetrics) -> Self {
    metrics.0.active.store(true, Relaxed);
    let mut queues = Vec::new();
    let mut finished = Vec::new();
    for mut handler in handlers {
      let queue = Arc::new(Queue::default());
      let worker = CloseOnExit(queue.clone());
      let (tx, rx) = oneshot::channel();
      std::thread::spawn(move || {
        worker.0.run(handler.as_mut());
        drop(handler);
        drop(worker);
        let _ = tx.send(());
      });
      queues.push(queue);
      finished.push(rx);
    }
    Self {
      capacity: capacity.max(1),
      queues,
      metrics,
      finished: Mutex::new(finished),
    }
  }

  pub(super) fn push(&self, event: &Arc<Event>) {
    let bytes = payload_bytes(event);
    for queue in &self.queues {
      if !queue.push(event, bytes, self.capacity) {
        self.metrics.write_failed();
        tracing::error!("persistence writer stopped or exceeded its drain deadline before event delivery");
      }
    }
  }

  pub(super) fn begin_drain(&self, grace: Duration) {
    let deadline = Instant::now() + grace;
    for queue in &self.queues {
      queue.pending.lock().unwrap().admission_deadline.get_or_insert(deadline);
      queue.space.notify_all();
    }
  }

  pub(super) fn rejected(&self) -> bool {
    self.queues.iter().any(|q| q.pending.lock().unwrap().rejected)
  }

  pub(super) fn status(&self) -> PersistenceStatus {
    let mut status = PersistenceStatus {
      last_write_ms: self.metrics.0.last_write.load(Relaxed).checked_sub(1),
      write_failures: self.metrics.0.failures.load(Relaxed),
      pending_bodies: self.metrics.0.bodies.load(Relaxed),
      ..Default::default()
    };
    for queue in &self.queues {
      let q = queue.pending.lock().unwrap();
      status.queue_depth = status.queue_depth.max(q.len() as u64);
      if let Some(oldest) = q.oldest {
        status.oldest_pending_ms = status.oldest_pending_ms.max(millis(oldest.elapsed()));
      }
    }
    status
  }

  pub(super) fn progress(&self) -> u64 {
    self
      .queues
      .iter()
      .map(|queue| queue.pending.lock().unwrap().processed)
      .sum()
  }

  pub(super) async fn shutdown(&self) {
    for queue in &self.queues {
      queue.close();
    }
    let finished = std::mem::take(&mut *self.finished.lock().unwrap());
    for worker in finished {
      if worker.await.is_err() {
        self.metrics.write_failed();
        tracing::error!("persistence worker panicked before shutdown");
      }
    }
  }
}

impl Drop for Persistence {
  fn drop(&mut self) {
    self.metrics.0.active.store(false, Relaxed);
    for queue in &self.queues {
      queue.close();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::event::EventBus;
  use crate::request_event::RequestEvent;
  use std::sync::mpsc;

  struct SlowWriter {
    entered: Option<mpsc::Sender<()>>,
    resume: mpsc::Receiver<()>,
    seen: Arc<Mutex<Vec<i64>>>,
  }

  impl EventHandler for SlowWriter {
    fn handle(&mut self, event: &Event) {
      if let Some(entered) = self.entered.take() {
        entered.send(()).unwrap();
        self.resume.recv_timeout(Duration::from_secs(10)).unwrap();
      }
      let Event::Requests(r) = event else {
        panic!("unexpected telemetry")
      };
      self.seen.lock().unwrap().push(r.ts);
    }
  }

  fn event(ts: i64) -> Event {
    Event::Requests(RequestEvent {
      request_id: "example".into(),
      attempt: 0,
      ts,
      payload: RequestEventPayload::Stage(StageEvent::Completed {
        success: true,
        attempts: 1,
      }),
    })
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn saturation_waits_without_dropping_or_hiding_in_flight_writes() {
    let (entered, started) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let writer = SlowWriter {
      entered: Some(entered),
      resume: wait,
      seen: seen.clone(),
    };
    let metrics = PersistenceMetrics::default();
    let bus = EventBus::with_persistence(2, vec![Box::new(writer)], metrics.clone());
    let mut observer = bus.subscribe();
    bus.emit(event(0));
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    bus.emit(event(1));
    let producer = tokio::spawn({
      let bus = bus.clone();
      async move {
        for index in 2..1024 {
          bus.emit(event(index));
        }
      }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(!producer.is_finished());
    let status = bus.persistence_status().unwrap();
    assert_eq!(status.queue_depth, 2);
    assert!(status.oldest_pending_ms > 0);
    assert_eq!(status.last_write_ms, None);
    assert_eq!(bus.persistence_progress(), 0);
    resume.send(()).unwrap();
    producer.await.unwrap();
    assert!(matches!(
      observer.try_recv(),
      Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
    ));
    drop(observer);
    bus.shutdown().await;
    assert_eq!(bus.persistence_progress(), 1024);
    assert_eq!(*seen.lock().unwrap(), (0..1024).collect::<Vec<_>>());
    metrics.body_queued();
    metrics.write_finished(Duration::from_millis(17));
    metrics.write_failed();
    let status = bus.persistence_status().unwrap();
    assert_eq!(status.queue_depth, 0);
    assert_eq!(status.oldest_pending_ms, 0);
    assert_eq!(status.last_write_ms, Some(17));
    assert_eq!(status.pending_bodies, 1);
    assert_eq!(status.write_failures, 1);
    metrics.body_finished();
    assert_eq!(bus.persistence_status().unwrap().pending_bodies, 0);
    assert_eq!(EventBus::new(16).persistence_status(), None);
  }

  #[test]
  fn a_single_oversize_capture_can_drain() {
    let queue = Queue::default();
    assert!(queue.push(&Arc::new(event(0)), MAX_BUFFERED_BYTES + 1, 20));
    let pending = queue.pending.lock().unwrap();
    assert_eq!(pending.len(), 1);
    assert!(pending.bytes > MAX_BUFFERED_BYTES);
  }

  #[tokio::test]
  async fn shutdown_deadline_wakes_a_producer_blocked_before_http_drain() {
    let (entered, started) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let writer = SlowWriter {
      entered: Some(entered),
      resume: wait,
      seen: seen.clone(),
    };
    let bus = EventBus::with_persistence(1, vec![Box::new(writer)], Default::default());
    bus.emit(event(0));
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let (done, done_rx) = mpsc::channel();
    let producer = std::thread::spawn({
      let bus = bus.clone();
      move || {
        bus.emit(event(1));
        done.send(()).unwrap();
      }
    });
    assert!(done_rx.recv_timeout(Duration::from_millis(10)).is_err());
    bus.begin_drain(Duration::from_millis(20));
    done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    producer.join().unwrap();
    assert!(bus.persistence_rejected());
    assert_eq!(bus.persistence_status().unwrap().write_failures, 1);
    resume.send(()).unwrap();
    bus.shutdown().await;
    assert_eq!(*seen.lock().unwrap(), vec![0]);
  }
}
