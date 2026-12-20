//! Commit adjacent pipeline stages together. A batch holds exactly one day
//! lock, so a midnight rollover never acquires day locks in opposite orders.

use super::*;
use crate::request_files::RequestDayLock;
use std::collections::HashMap;
use std::time::Instant;

impl RequestEventHandler {
  pub(super) fn write_batch(&mut self, events: &[Arc<Event>]) {
    let requests: Vec<_> = events
      .iter()
      .filter_map(|event| match event.as_ref() {
        Event::Requests(request) if !matches!(request.payload, RequestEventPayload::Custom(_)) => Some(request),
        _ => None,
      })
      .collect();
    self.write_groups(&requests);
  }

  fn write_groups(&mut self, mut events: &[&RequestEvent]) {
    while let Some(first) = events.first() {
      let start = Instant::now();
      let day = self.event_day(first);
      match crate::retry_busy(&self.metrics.clone(), || self.commit_day(&day, events)) {
        Ok(count) => {
          self.metrics.write_finished(start.elapsed());
          events = &events[count..];
        }
        Err(error) if crate::is_busy(&error) => {
          // The supervisor has stopped waiting. A lock applies to a whole
          // day, so bisecting here would multiply the shutdown timeout.
          for request in events {
            self.report_failure(request, &error);
          }
          break;
        }
        Err(_) if events.len() > 1 => {
          // Rollback has restored the pins. Isolate a bad stage without
          // discarding its neighbors or changing their delivery order.
          let (left, right) = events.split_at(events.len() / 2);
          self.write_groups(left);
          events = right;
        }
        Err(error) => {
          self.report_failure(first, &error);
          events = &events[1..];
        }
      }
    }
  }

  fn event_day(&self, request: &RequestEvent) -> String {
    let id = composite_request_id(&request.request_id, request.attempt);
    let ts = match &request.payload {
      RequestEventPayload::Record(RecordEvent::IngressRejected(rejection)) => rejection.started_ts,
      _ => request.ts,
    };
    self.db.request_day_or_ts(&id, ts)
  }

  fn commit_day(&mut self, day: &str, events: &[&RequestEvent]) -> Result<usize> {
    let path = self.db.day_path(day);
    let _lock = RequestDayLock::try_acquire(&path)?;
    let conn = self.db.conn_for_day(day)?;
    conn.connection.execute_batch("BEGIN IMMEDIATE")?;
    if self.compactor.is_some() && conn.schema_version >= 10 {
      conn.staged = Some(Vec::new());
    }
    self.db.batch_day = Some(day.to_owned());
    // Only the pins touched by this transaction need rollback. Never copy
    // the full map of concurrent requests, or publish uncommitted body cache entries.
    let mut before = HashMap::new();
    let result = (|| {
      let mut count = 0;
      for &request in events {
        if self.event_day(request) != day {
          break;
        }
        let id = composite_request_id(&request.request_id, request.attempt);
        before
          .entry(id.clone())
          .or_insert_with(|| self.db.request_meta.get(&id).cloned());
        self.write_event(request)?;
        count += 1;
      }
      self.db.conn_for_day(day)?.connection.execute_batch("COMMIT")?;
      Ok(count)
    })();
    self.db.batch_day = None;
    let conn = self.db.conns.get_mut(day).expect("batch owns its connection");
    let staged = conn.staged.take();
    if result.is_err() {
      if !conn.connection.is_autocommit() && conn.connection.execute_batch("ROLLBACK").is_err() {
        // Closing a failed connection also rolls back any open transaction.
        self.db.conns.remove(day);
        self.db.order.retain(|key| key != day);
      }
      for (id, original) in before {
        match original {
          Some(meta) => {
            self.db.request_meta.insert(id, meta);
          }
          None => {
            self.db.request_meta.remove(&id);
          }
        }
      }
    } else if let (Some(compactor), Some(ids)) = (&self.compactor, staged) {
      for id in ids {
        compactor.notify(day, &id);
      }
    }
    self.db.release_idle(day);
    result
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::requests::{day_key, open_day_db, read_request_row};
  use rusqlite::Connection;
  use tokn_core::event::EventBus;

  fn request(id: &str, ts: i64, payload: RequestEventPayload) -> RequestEvent {
    RequestEvent {
      request_id: id.into(),
      attempt: 0,
      ts,
      payload,
    }
  }

  fn start(id: &str, ts: i64) -> RequestEvent {
    request(
      id,
      ts,
      RequestEventPayload::Stage(StageEvent::Started {
        request_endpoint: RequestEndpoint::custom("/test"),
      }),
    )
  }

  fn complete(id: &str, ts: i64) -> RequestEvent {
    request(
      id,
      ts,
      RequestEventPayload::Stage(StageEvent::Completed {
        success: true,
        attempts: 1,
      }),
    )
  }

  #[test]
  fn one_commit_keeps_stage_order_and_rotates_after_the_pinned_request() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut handler = RequestEventHandler::new(dir.path().to_owned())?;
    let ts = time::macros::datetime!(2026-05-01 23:59:59 UTC).unix_timestamp() * 1000;
    let first = start("first", ts);
    let end = complete("first", ts + 1500);
    let next = start("next", ts + 1600);
    let db = open_day_db(&dir.path().join("2026-05-01.db"))?;
    let version = |db: &Connection| db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0));
    let before = version(&db)?;
    handler.write_groups(&[&first, &end, &next]);
    assert_eq!(version(&db)?, before + 1);
    assert_eq!(
      db.query_row(
        "SELECT json_extract(ctx_json, '$.latency_ms') FROM request_connection",
        [],
        |row| row.get::<_, i64>(0)
      )?,
      1500
    );
    assert_eq!(handler.db.pinned_day("first"), None);
    assert_eq!(handler.db.pinned_day("next"), Some("2026-05-02"));
    assert!(dir.path().join("2026-05-02.db").exists());
    Ok(())
  }

  #[test]
  fn failed_batch_restores_pins_then_isolates_the_failing_stage() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut handler = RequestEventHandler::new(dir.path().to_owned())?;
    let day = day_key(100);
    let db = open_day_db(&dir.path().join(format!("{day}.db")))?;
    db.execute_batch(
      "CREATE TRIGGER reject_one BEFORE INSERT ON request_connection WHEN NEW.request_id = 'bad'
      BEGIN SELECT RAISE(ABORT, 'rejected'); END",
    )?;
    handler.on_started("first", 0, 100, None)?;
    let requests = [
      &complete("first", 130),
      &start("second", 140),
      &start("bad", 150),
      &complete("second", 160),
    ];
    assert!(handler.commit_day(&day, &requests).is_err());
    assert_eq!(handler.db.pinned_day("first"), Some(day.as_str()));
    assert!(handler.db.pinned_day("second").is_none());
    assert_eq!(
      db.query_row(
        "SELECT count(*) FROM request_connection WHERE ctx_json IS NOT NULL",
        [],
        |r| r.get::<_, i64>(0)
      )?,
      0
    );
    handler.write_groups(&requests);
    assert!(handler.db.request_meta.is_empty());
    assert_eq!(
      db.query_row(
        "SELECT count(*) FROM request_connection WHERE ctx_json IS NOT NULL",
        [],
        |r| r.get::<_, i64>(0)
      )?,
      2
    );
    Ok(())
  }

  #[tokio::test]
  async fn a_busy_day_retains_the_entire_batch_until_the_lock_is_available() -> anyhow::Result<()> {
    use std::time::Duration;
    let dir = tempfile::tempdir()?;
    let ts = crate::requests::now_unix_ms();
    let file = dir.path().join(format!("{}.db", day_key(ts)));
    let lock = RequestDayLock::try_acquire(&file)?;
    let metrics = PersistenceMetrics::default();
    let handler = RequestEventHandler::new(dir.path().to_owned())?.buffered(metrics.clone())?;
    let bus = EventBus::with_persistence(8, vec![Box::new(handler)], metrics);
    bus.emit_request(start("held", ts));
    bus.emit_request(complete("held", ts + 10));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!file.exists());
    let status = bus.persistence_status().unwrap();
    assert_eq!(status.queue_depth, 2);
    assert!(status.oldest_pending_ms > 0);
    drop(lock);
    tokio::time::timeout(Duration::from_secs(5), bus.shutdown()).await?;
    assert_eq!(bus.persistence_status().unwrap().write_failures, 0);
    let row = read_request_row(dir.path(), "held")?.unwrap();
    assert_eq!(row["ctx_json"]["latency_ms"], 10);
    Ok(())
  }

  #[tokio::test]
  async fn buffered_writes_keep_only_allowed_captures_after_shutdown() -> anyhow::Result<()> {
    let ts = crate::requests::now_unix_ms();
    for enabled in [true, false] {
      let dir = tempfile::tempdir()?;
      let metrics = PersistenceMetrics::default();
      let handler = RequestEventHandler::with_options(
        dir.path().to_owned(),
        RequestPersistenceOptions {
          record_request_bodies: enabled,
          body_max_bytes: 3,
        },
      )?
      .buffered(metrics.clone())?;
      let bus = EventBus::with_persistence(16, vec![Box::new(handler)], metrics);
      for (id, body) in [("allowed", b"abc".as_slice()), ("large", b"omitted".as_slice())] {
        bus.emit_request(start(id, ts));
        bus.emit_request(request(
          id,
          ts + 1,
          RequestEventPayload::Record(RecordEvent::UpstreamBody {
            body: bytes::Bytes::from_static(body),
            error: None,
          }),
        ));
        bus.emit_request(complete(id, ts + 2));
      }
      bus.shutdown().await;
      let status = bus.persistence_status().unwrap();
      assert_eq!(status.queue_depth, 0);
      assert_eq!(status.write_failures, 0);
      assert!(status.last_write_ms.is_some());
      for id in ["allowed", "large"] {
        let row = read_request_row(dir.path(), id)?.unwrap();
        assert_eq!(row["ctx_json"]["latency_ms"], 2);
        if enabled && id == "allowed" {
          assert_eq!(row["outbound_resp_body"], "abc");
        } else {
          assert!(row["outbound_resp_body"].is_null());
        }
      }
    }
    Ok(())
  }
}
