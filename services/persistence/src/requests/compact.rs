//! Inline bodies are already durable and readable. This worker only changes
//! their representation. A notification can be lost without losing a capture.

use super::{bodies, day_key, is_valid_request_day, now_unix};
use crate::request_archive::FIELDS;
use crate::request_files::RequestDayLock;
#[cfg(not(unix))]
use crate::request_files::StableFile as DayFile;
use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use tokn_core::event::PersistenceMetrics;

/// Mark only new captures. Older upgraded days can legitimately have inline
/// data (including TEXT) whose representation must be preserved verbatim.
pub(super) fn mark(conn: &Connection, id: &str) -> Result<()> {
  conn.execute(
    "UPDATE request_connection SET ctx_json=json_set(coalesce(ctx_json,'{}'),'$._pending_bodies',1)
     WHERE request_id=?1",
    [id],
  )?;
  Ok(())
}

struct Job {
  day: String,
  id: String,
}

#[derive(Default)]
struct Control {
  stop: AtomicBool,
  rescan: AtomicBool,
  metrics: PersistenceMetrics,
}

pub(super) struct Compactor {
  wake: Option<mpsc::SyncSender<Job>>,
  control: Arc<Control>,
  thread: Option<thread::JoinHandle<()>>,
}

impl Compactor {
  pub(super) fn start(dir: PathBuf, depth: u8, window: u8, metrics: PersistenceMetrics) -> Result<Self> {
    let (wake, jobs) = mpsc::sync_channel(128);
    let control = Arc::new(Control {
      metrics,
      ..Control::default()
    });
    let mut worker = Worker {
      dir: dir.canonicalize()?,
      depth,
      window,
      cache: bodies::BodyCache::default(),
      control: control.clone(),
    };
    let thread = thread::Builder::new()
      .name("request-bodies".into())
      .spawn(move || worker.run(jobs))?;
    Ok(Self {
      wake: Some(wake),
      control,
      thread: Some(thread),
    })
  }

  /// The channel contains hints only, never payloads. Saturation must not
  /// stall the writer. A recovery pass will see the marker on disk.
  pub(super) fn notify(&self, day: &str, id: &str) {
    let Some(wake) = &self.wake else { return };
    self.control.metrics.body_queued();
    if let Err(error) = wake.try_send(Job {
      day: day.into(),
      id: id.into(),
    }) {
      self.control.metrics.body_finished();
      if matches!(error, mpsc::TrySendError::Disconnected(_)) {
        self.control.metrics.write_failed();
      }
      self.control.rescan.store(true, Ordering::Release);
    }
  }

  pub(super) fn finish(&mut self) {
    self.control.stop.store(true, Ordering::Release);
    self.wake.take();
    if self.thread.take().is_some_and(|thread| thread.join().is_err()) {
      self.control.metrics.write_failed();
      tracing::error!("request body worker panicked");
    }
  }
}

impl Drop for Compactor {
  fn drop(&mut self) {
    self.finish();
  }
}

struct Worker {
  dir: PathBuf,
  depth: u8,
  window: u8,
  cache: bodies::BodyCache,
  control: Arc<Control>,
}

impl Worker {
  fn run(&mut self, jobs: mpsc::Receiver<Job>) {
    let mut next_scan = Instant::now();
    self.control.rescan.store(true, Ordering::Release);
    while !self.stopping() {
      if Instant::now() >= next_scan && self.control.rescan.swap(false, Ordering::AcqRel) {
        // As with request readback, include a request spanning UTC midnight.
        // Never sweep an entire history directory on worker registration.
        let now = now_unix();
        for day in [day_key(now), day_key(now - 86_400)] {
          if let Err(error) = self.recover(&day) {
            self.retry(error);
          }
        }
        next_scan = Instant::now() + Duration::from_secs(10);
      }
      match jobs.recv_timeout(Duration::from_secs(1)) {
        Ok(job) => {
          if let Err(error) = self.compact(&job.day, &job.id) {
            self.retry(error);
          }
          self.control.metrics.body_finished();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => break,
        Err(mpsc::RecvTimeoutError::Timeout) => {}
      }
    }
    for _ in jobs.try_iter() {
      self.control.metrics.body_finished();
    }
  }

  fn stopping(&self) -> bool {
    self.control.stop.load(Ordering::Acquire)
  }

  fn retry(&self, error: crate::Error) {
    self.control.rescan.store(true, Ordering::Release);
    if crate::is_busy(&error) {
      return;
    }
    self.control.metrics.write_failed();
    tracing::warn!(?error, "request body compaction deferred; inline captures retained");
  }

  fn recover(&mut self, day: &str) -> Result<()> {
    let Some((file, mut db)) = open_day(&self.dir, day)? else {
      return Ok(());
    };
    // Keyset pages bound both memory and the read-lock duration. Freeze
    // the end of this pass so new arrivals cannot starve the wake channel.
    let through: i64 = db.query_row("SELECT coalesce(max(rowid),0) FROM request_connection", [], |r| {
      r.get(0)
    })?;
    let mut after = 0;
    while after < through && !self.stopping() {
      let before = after;
      let ids = pending_ids(&db, &mut after, through)?;
      if after == before {
        break;
      }
      for id in ids {
        if self.stopping() {
          break;
        }
        self.control.metrics.body_queued();
        let result = self.compact_request(&file, &mut db, &id);
        self.control.metrics.body_finished();
        if let Err(error) = result {
          if crate::is_busy(&error) {
            return Err(error);
          }
          self.retry(error);
        }
      }
    }
    Ok(())
  }

  fn compact(&mut self, day: &str, id: &str) -> Result<()> {
    let Some((file, mut db)) = open_day(&self.dir, day)? else {
      return Ok(());
    };
    if !db
      .prepare("SELECT 1 FROM request_connection WHERE request_id=?1 AND json_extract(ctx_json,'$._pending_bodies')=1")?
      .exists([id])?
    {
      return Ok(());
    }
    self.compact_request(&file, &mut db, id)
  }

  fn compact_request(&mut self, file: &DayFile, db: &mut Connection, id: &str) -> Result<()> {
    let mut scope = DefaultHasher::new();
    file.path().hash(&mut scope);
    #[cfg(unix)]
    file.identity.hash(&mut scope);
    self.cache.set_scope(scope.finish());
    // Handle a single capture at a time. Paired bases are committed first.
    for (slot, (table, body, headers)) in FIELDS.into_iter().enumerate() {
      if self.stopping() {
        return Ok(());
      }
      let capture = db
        .query_row(
          &format!(
            "SELECT {body}, CAST({headers} AS BLOB) FROM {table} JOIN request_connection USING(request_id)
          WHERE request_id=?1 AND {body} IS NOT NULL AND json_extract(ctx_json,'$._pending_bodies')=1"
          ),
          [id],
          |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
        )
        .optional()?;
      let Some((wire, captured_headers)) = capture else {
        continue;
      };
      let sources = bodies::Sources {
        db,
        cache: Some(&self.cache),
        depth: self.depth,
        window: self.window,
      };
      let prepared = sources.prepare(id, slot as u8, captured_headers.as_deref(), &wire)?;
      let Some(_lock) = self.write_lock(file)? else {
        return Ok(());
      };
      let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
      // A later transport record can replace the intent-time body or
      // correct its encoding during preparation. Never publish stale data.
      if tx.execute(
        &format!("UPDATE {table} SET {body}=NULL WHERE request_id=?1 AND {body}=?2 AND CAST({headers} AS BLOB) IS ?3
          AND EXISTS (SELECT 1 FROM request_connection WHERE request_id=?1 AND json_extract(ctx_json,'$._pending_bodies')=1)"),
        rusqlite::params![id, wire, captured_headers],
      )? == 0
      {
        self.control.rescan.store(true, Ordering::Release);
        return Ok(());
      }
      let mut writer = bodies::Writer::new(tx, Some(&mut self.cache), self.depth, self.window);
      writer.write_prepared(id, slot as u8, Some(prepared))?;
      let done = clear_if_finished(&writer, id)?;
      writer.commit()?;
      if done {
        return Ok(());
      }
    }
    // A subsequent stage can remove an oversized or disabled body before
    // this worker sees the corresponding notification.
    if let Some(_lock) = self.write_lock(file)? {
      clear_if_finished(db, id)?;
    }
    Ok(())
  }

  fn write_lock(&self, file: &DayFile) -> Result<Option<RequestDayLock>> {
    // Let an overlapping writer finish before discarding expensive work.
    // A long maintenance operation should defer this day, not pin shutdown.
    let deadline = Instant::now() + Duration::from_millis(20);
    while !self.stopping() {
      match RequestDayLock::try_acquire(file.path()) {
        Ok(lock) => {
          file.revalidate()?;
          return Ok((!archived(file.path())?).then_some(lock));
        }
        Err(error) if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
          thread::sleep(Duration::from_millis(5));
        }
        Err(error) => return Err(error.into()),
      }
    }
    Ok(None)
  }
}

fn pending_ids(db: &Connection, after: &mut i64, through: i64) -> Result<Vec<String>> {
  let mut stmt = db.prepare_cached(
    "SELECT rowid, CASE WHEN instr(ctx_json, '_pending_bodies') AND json_valid(ctx_json) THEN
       CASE WHEN json_extract(ctx_json, '$._pending_bodies')=1 THEN request_id END END
     FROM request_connection WHERE rowid>?1 AND rowid<=?2 ORDER BY rowid LIMIT 256",
  )?;
  let mut rows = stmt.query([*after, through])?;
  let mut ids = Vec::new();
  while let Some(row) = rows.next()? {
    *after = row.get(0)?;
    if let Some(id) = row.get::<_, Option<String>>(1)? {
      ids.push(id);
    }
  }
  Ok(ids)
}

fn clear_if_finished(db: &Connection, id: &str) -> Result<bool> {
  Ok(
    db.execute(
      "UPDATE request_connection SET ctx_json=json_remove(ctx_json, '$._pending_bodies')
     WHERE request_id=?1 AND json_extract(ctx_json, '$._pending_bodies')=1
       AND NOT EXISTS (SELECT 1 FROM request_downstream WHERE request_id=?1 AND
         (inbound_req_body IS NOT NULL OR inbound_resp_body IS NOT NULL))
       AND NOT EXISTS (SELECT 1 FROM request_upstream WHERE request_id=?1 AND
         (outbound_req_body IS NOT NULL OR outbound_resp_body IS NOT NULL))",
      [id],
    )? != 0,
  )
}

fn archived(path: &Path) -> io::Result<bool> {
  for extension in ["pack.zst", "pack.xz", "db.zstd", "db.xz"] {
    if path.with_extension(extension).try_exists()? {
      return Ok(true);
    }
  }
  Ok(false)
}

// In addition to the writer's identity check, reject links while discovering
// old pending captures. The compactor never creates or migrates day files.
#[cfg(unix)]
struct DayFile {
  path: PathBuf,
  identity: super::DayIdentity,
}

#[cfg(unix)]
impl DayFile {
  fn open(path: &Path) -> io::Result<Self> {
    use std::os::unix::fs::MetadataExt;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
      return Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected regular single-link request database",
      ));
    }
    Ok(Self {
      path: path.into(),
      identity: super::DayIdentity::from_metadata(&metadata),
    })
  }

  fn path(&self) -> &Path {
    &self.path
  }

  fn revalidate(&self) -> io::Result<()> {
    if Self::open(self.path())?.identity != self.identity {
      return Err(io::Error::other("request database changed during compaction"));
    }
    Ok(())
  }
}

fn open_day(dir: &Path, day: &str) -> Result<Option<(DayFile, Connection)>> {
  if !is_valid_request_day(day) {
    return Ok(None);
  }
  let path = dir.join(format!("{day}.db"));
  if !path.try_exists()? || archived(&path)? {
    return Ok(None);
  }
  let file = DayFile::open(&path)?;
  let db = Connection::open_with_flags(
    &path,
    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
  )?;
  db.busy_timeout(Duration::from_millis(50))?;
  file.revalidate()?;
  if crate::migrate::read_current_version(&db)? != super::latest_version() {
    return Ok(None);
  }
  Ok(Some((file, db)))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::request_archive::{BODY_IS_DECODED, INBOUND_REQUEST_SLOT, OUTBOUND_RESPONSE_SLOT};
  use flate2::{write::GzEncoder, Compression};
  use std::io::Write;

  fn fixture(dir: &Path, day: &str) -> Result<Connection> {
    let db = crate::requests::open_day_db(&dir.join(format!("{day}.db")))?;
    db.execute_batch(
      "INSERT INTO request_connection(request_id, ts, ctx_json)
       VALUES ('capture', 1, '{\"latency_ms\":29}'), ('legacy', 2, NULL);
       INSERT INTO request_downstream(request_id, inbound_req_body)
       VALUES ('capture', x'616263'), ('legacy', 'abc');",
    )?;
    mark(&db, "capture")?;
    Ok(db)
  }

  fn worker(dir: &Path) -> Worker {
    Worker {
      dir: dir.canonicalize().unwrap(),
      depth: 4,
      window: 2,
      cache: bodies::BodyCache::default(),
      control: Arc::default(),
    }
  }

  #[test]
  fn recovery_normalizes_only_marked_captures_and_keeps_metadata() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let day = day_key(now_unix() - 86_400);
    let db = fixture(tmp.path(), &day)?;
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(b"abc")?;
    db.execute(
      r#"INSERT INTO request_upstream(request_id, outbound_resp_headers, outbound_resp_body)
         VALUES ('capture', '{"content-encoding":"gzip"}', ?1)"#,
      [gzip.finish()?],
    )?;
    let mut worker = worker(tmp.path());
    worker.recover(&day)?;
    // A late notification for a job that was already recovered is harmless.
    worker.compact(&day, "capture")?;
    assert_eq!(
      bodies::read(&db, "capture", INBOUND_REQUEST_SLOT)?,
      Some((b"abc".to_vec(), 0))
    );
    assert_eq!(
      bodies::read(&db, "capture", OUTBOUND_RESPONSE_SLOT)?,
      Some((b"abc".to_vec(), BODY_IS_DECODED))
    );
    assert_eq!(bodies::read(&db, "legacy", INBOUND_REQUEST_SLOT)?, None);
    assert!(db.query_row(
      "SELECT inbound_req_body IS NULL AND outbound_resp_body IS NULL
         AND ctx_json='{\"latency_ms\":29}' AND (SELECT count(*) FROM body_objects)=1
       FROM requests WHERE request_id='capture'",
      [],
      |row| row.get::<_, bool>(0)
    )?);
    Ok(())
  }

  #[test]
  fn rollback_retains_inline_bytes_and_restart_recovers_without_notification() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let day = day_key(now_unix());
    let db = fixture(tmp.path(), &day)?;
    db.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON request_bodies BEGIN SELECT raise(ABORT,'busy'); END;")?;
    assert!(worker(tmp.path()).compact(&day, "capture").is_err());
    assert!(db.query_row(
      "SELECT inbound_req_body=x'616263' AND json_extract(ctx_json,'$._pending_bodies')=1
         AND (SELECT count(*) FROM body_objects)=0
       FROM requests WHERE request_id='capture'",
      [],
      |row| row.get::<_, bool>(0)
    )?);
    db.execute_batch("DROP TRIGGER fail;")?;
    let mut worker = Compactor::start(tmp.path().into(), 4, 2, PersistenceMetrics::default())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while bodies::read(&db, "capture", INBOUND_REQUEST_SLOT)?.is_none() {
      assert!(Instant::now() < deadline, "worker did not recover marked capture");
      thread::sleep(Duration::from_millis(10));
    }
    worker.finish();
    assert_eq!(
      bodies::read(&db, "capture", INBOUND_REQUEST_SLOT)?,
      Some((b"abc".to_vec(), 0))
    );
    Ok(())
  }

  #[test]
  fn maintenance_and_published_archives_are_respected() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let day = day_key(now_unix());
    let path = tmp.path().join(format!("{day}.db"));
    let db = fixture(tmp.path(), &day)?;
    let mut worker = worker(tmp.path());
    let lock = RequestDayLock::try_acquire(&path)?;
    assert!(worker.compact(&day, "capture").is_err());
    drop(lock);
    std::fs::write(path.with_extension("pack.zst"), [])?;
    worker.recover(&day)?;
    assert_eq!(bodies::read(&db, "capture", INBOUND_REQUEST_SLOT)?, None);
    worker.compact("2000-01-01", "missing")?;
    assert!(!tmp.path().join("2000-01-01.db").exists());
    Ok(())
  }
}
