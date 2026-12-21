use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use flate2::{write::GzEncoder, Compression};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tokn_core::util::now_unix_ms;
use tokn_persistence::requests::{day_key, open_day_db};
use tokn_persistence::UsageDb;

use crate::{trends_activity, trends_model_usage, trends_period, DailyActivity, DbPaths, UsageSummary};

const EDIT: &str = "/backend-api/codex/images/edits";
const GENERATE: &str = "/backend-api/codex/images/generations";

struct History {
  _dir: tempfile::TempDir,
  paths: DbPaths,
  ts: i64,
}

impl History {
  fn new() -> Self {
    let dir = tempfile::tempdir().unwrap();
    let paths = DbPaths {
      usage_db: dir.path().join("usage.db"),
      sessions_db: dir.path().join("sessions.db"),
      requests_dir: dir.path().join("requests"),
    };
    drop(UsageDb::open(&paths.usage_db).unwrap());
    Self {
      _dir: dir,
      paths,
      ts: now_unix_ms() - 180_000,
    }
  }

  fn day_db(&self) -> PathBuf {
    self.paths.requests_dir.join(format!("{}.db", day_key(self.ts)))
  }

  fn record(&self, id: &str, endpoint: &str, status: u16, params: Option<Value>, usage: Option<Value>) {
    let db = Connection::open(&self.paths.usage_db).unwrap();
    db.execute(
      "INSERT INTO requests (ts, request_id, endpoint, status, params_json, usage_json, model, provider_id, account_id)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'test-model', 'provider', 'account')",
      params![
        self.ts,
        id,
        endpoint,
        status,
        params.map(|p| p.to_string()),
        usage.map(|u| u.to_string())
      ],
    )
    .unwrap();
  }

  fn capture(&self, id: &str, endpoint: &str, body: &str) {
    let db = open_day_db(&self.day_db()).unwrap();
    db.execute(
      "INSERT INTO request_connection (request_id, ts, endpoint) VALUES (?1, ?2, ?3)",
      params![id, self.ts, endpoint],
    )
    .unwrap();
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(body.as_bytes()).unwrap();
    db.execute(
      r#"INSERT INTO request_downstream (request_id, inbound_resp_headers, inbound_resp_body)
         VALUES (?1, '{"content-encoding":"gzip"}', ?2)"#,
      params![id, gzip.finish().unwrap()],
    )
    .unwrap();
  }

  fn activity(&self) -> DailyActivity {
    let day = day_key(self.ts);
    trends_activity(&self.paths)
      .unwrap()
      .into_iter()
      .find(|row| row.day == day)
      .unwrap()
  }

  fn models(&self) -> Vec<UsageSummary> {
    trends_model_usage(&self.paths, Duration::from_secs(3600)).unwrap()
  }
}

#[test]
fn recovers_gzip_reports_and_preserves_normalized_totals_without_writes() {
  let history = History::new();
  history.record("edit", EDIT, 200, Some(json!({"initiator": "user"})), None);
  history.capture(
    "edit",
    EDIT,
    &json!({"usage": {
      "input_tokens": 12, "output_tokens": 5, "total_tokens": 17,
      "input_tokens_details": {"image_tokens": 9, "text_tokens": 3},
      "output_tokens_details": {"image_tokens": 5, "text_tokens": 0}
    }})
    .to_string(),
  );
  history.record(
    "generated",
    GENERATE,
    200,
    None,
    Some(json!({
      "kind":"responses", "input":4, "output":8, "total":12,
      "input_image_tokens":0, "input_text_tokens":4, "output_image_tokens":8, "output_text_tokens":0
    })),
  );
  history.capture(
    "generated",
    GENERATE,
    r#"{"usage":{"input_tokens":999,"output_tokens":999}}"#,
  );

  let usage = std::fs::read(&history.paths.usage_db).unwrap();
  let requests = std::fs::read(history.day_db()).unwrap();
  let day = history.activity();
  assert_eq!(day, history.activity());
  assert_eq!(day.requests, 2);
  assert_eq!(
    (day.input_tokens, day.output_tokens, day.total_tokens),
    (Some(16), Some(13), Some(29))
  );
  let images = day.image_usage.unwrap();
  assert_eq!((images.requests, images.inputs), (2, 1));
  assert_eq!((images.edits, images.generations), (1, 1));
  assert_eq!((images.breakdown_reports, images.recovered), (2, 1));
  assert_eq!(images.total_tokens, Some(29));
  assert_eq!(
    (images.input_image_tokens, images.input_text_tokens),
    (Some(9), Some(7))
  );
  assert_eq!(
    (images.output_image_tokens, images.output_text_tokens),
    (Some(13), Some(0))
  );

  let models = history.models();
  assert_eq!(models.len(), 2);
  let user = models.iter().find(|m| m.initiator.as_deref() == Some("user")).unwrap();
  assert_eq!((user.count, user.input_tokens, user.output_tokens), (1, 12, 5));
  let other = models.iter().find(|m| m.initiator.is_none()).unwrap();
  assert_eq!((other.count, other.input_tokens, other.output_tokens), (1, 4, 8));
  assert_eq!(usage, std::fs::read(&history.paths.usage_db).unwrap());
  assert_eq!(requests, std::fs::read(history.day_db()).unwrap());
}

#[test]
fn completed_events_fill_only_missing_counts_including_a_missing_direction() {
  let history = History::new();
  let stream = concat!(
    "data: {\"type\":\"image_edit.partial_image\",\"usage\":{\"output_tokens\":999}}\n\n",
    "data: {\"type\":\"image_edit.completed\",\"usage\":{\"input_tokens\":7,\"output_tokens\":3,",
    "\"total_tokens\":10,\"output_tokens_details\":{\"text_tokens\":0}}}\n\n",
    "data: [DONE]\n\n"
  );
  history.record(
    "partial",
    EDIT,
    200,
    None,
    Some(json!({"input":7,"input_image_tokens":4})),
  );
  history.capture("partial", EDIT, stream);
  history.record("total", EDIT, 200, None, Some(json!({"output":0,"total":11})));
  history.capture("total", EDIT, stream);
  let day = history.activity();
  let period = trends_period(&history.paths, &day.day, 1).unwrap();
  assert_eq!(period[0].activity, day);
  let model = &period[0].models[0];
  assert_eq!(
    (model.input_tokens, model.output_tokens, model.total_tokens),
    (Some(14), Some(3), Some(21))
  );
  assert_eq!(
    (day.input_tokens, day.output_tokens, day.total_tokens),
    (Some(14), Some(3), Some(21))
  );
  let images = day.image_usage.unwrap();
  assert_eq!((images.edits, images.recovered, images.breakdown_reports), (2, 2, 2));
  assert_eq!(images.total_tokens, Some(21));
  assert_eq!(images.input_image_tokens, Some(4));
  assert_eq!((images.output_text_tokens, images.output_image_tokens), (Some(0), None));
  let models = history.models();
  assert_eq!(models.len(), 1);
  assert_eq!(
    (models[0].count, models[0].input_tokens, models[0].output_tokens),
    (2, 14, 3)
  );
}

#[test]
fn recovers_only_the_matching_image_model_on_the_first_day_of_a_year() {
  let mut history = History::new();
  history.ts = time::macros::date!(2023 - 03 - 03)
    .midnight()
    .assume_utc()
    .unix_timestamp()
    * 1_000;
  history.record("edit", EDIT, 200, None, Some(json!({"input": 7})));
  history.capture(
    "edit",
    EDIT,
    r#"{"usage":{"input_tokens":7,"output_tokens":5,"total_tokens":12,"output_tokens_details":{"image_tokens":5}}}"#,
  );
  Connection::open(&history.paths.usage_db)
    .unwrap()
    .execute(
      r#"INSERT INTO requests (ts, model, usage_json) VALUES (?1, 'other', '{"input":3,"output":4}')"#,
      [history.ts],
    )
    .unwrap();
  let before = std::fs::read(&history.paths.usage_db).unwrap();
  let captures = std::fs::read(history.day_db()).unwrap();
  let year = trends_period(&history.paths, "2024-03-01", 365).unwrap();
  let first = &year[0];
  assert_eq!(first.activity.requests, 2);
  assert_eq!(first.activity.input_tokens, Some(10));
  assert_eq!(first.activity.output_tokens, Some(9));
  assert_eq!(first.activity.total_tokens, Some(19));
  let images = first.activity.image_usage.as_ref().unwrap();
  assert_eq!((images.recovered, images.edits, images.breakdown_reports), (1, 1, 1));
  assert_eq!(images.total_tokens, Some(12));
  assert_eq!(images.output_image_tokens, Some(5));
  assert_eq!(first.models.len(), 2);
  assert_eq!(first.models[0].model, "other");
  assert_eq!(first.models[0].total_tokens, Some(7));
  let model = &first.models[1];
  assert_eq!(model.model, "test-model");
  assert_eq!(
    (model.input_tokens, model.output_tokens, model.total_tokens),
    (Some(7), Some(5), Some(12))
  );
  assert!(year[1..].iter().all(|day| day.activity.image_usage.is_none()));
  assert_eq!(std::fs::read(&history.paths.usage_db).unwrap(), before);
  assert_eq!(std::fs::read(history.day_db()).unwrap(), captures);
}

#[test]
fn counts_current_inputs_independently_of_image_operations_and_ignores_replayed_images() {
  let history = History::new();
  let params = json!({"request_classification":{"purpose":"image_understanding","source":"request_field"}});
  history.record(
    "active",
    "responses",
    200,
    Some(json!({"active_image_input":true})),
    Some(json!({"input":11})),
  );
  history.record(
    "classified",
    "responses",
    200,
    Some(params.clone()),
    Some(json!({"input":10, "input_image_tokens":6})),
  );
  history.record(
    "replayed",
    "responses",
    200,
    Some(json!({"active_image_input":false})),
    Some(json!({"input":9,"input_image_tokens":3})),
  );
  history.record(
    "reported",
    "responses",
    200,
    None,
    Some(json!({"input":7, "input_image_tokens":5})),
  );
  history.record(
    "edit",
    EDIT,
    200,
    Some(params),
    Some(json!({"kind":"responses", "input":6, "input_image_tokens":4})),
  );
  history.record(
    "ordinary",
    "responses",
    200,
    None,
    Some(json!({"input":3, "input_image_tokens":0})),
  );
  history.record(
    "hosted",
    "responses",
    200,
    Some(json!({"active_image_input":false})),
    Some(json!({"input":4, "output":9, "input_image_tokens":2, "output_image_tokens":8})),
  );
  history.record(
    "compact",
    "responses",
    200,
    Some(json!({"request_classification":{"purpose":"compaction","source":"endpoint"}})),
    Some(json!({"input":6, "input_image_tokens":3})),
  );
  let day = history.activity();
  assert_eq!(day.requests, 8);
  assert_eq!(day.input_tokens, Some(56));
  let images = day.image_usage.unwrap();
  assert_eq!((images.requests, images.inputs), (3, 2));
  assert_eq!((images.edits, images.generations), (1, 1));
  assert_eq!(images.total_tokens, Some(30));
  assert_eq!((images.input_image_tokens, images.input_text_tokens), (Some(6), None));
  assert_eq!(images.output_image_tokens, Some(8));
  assert_eq!((images.breakdown_reports, images.recovered), (2, 0));
  assert!(!history.paths.requests_dir.exists());
}

#[test]
fn one_conversation_with_image_input_and_output_contributes_tokens_once() {
  let history = History::new();
  history.record(
    "both",
    "responses",
    200,
    Some(json!({"active_image_input":true})),
    Some(json!({"input":9, "output":5, "input_image_tokens":3, "output_image_tokens":4})),
  );
  let day = history.activity();
  let period = trends_period(&history.paths, &day.day, 1).unwrap();
  assert_eq!(period[0].activity, day);
  assert_eq!(period[0].models[0].total_tokens, Some(14));
  assert_eq!((day.requests, day.total_tokens), (1, Some(14)));
  let images = day.image_usage.unwrap();
  assert_eq!((images.requests, images.inputs, images.generations), (1, 1, 1));
  assert_eq!((images.breakdown_reports, images.recovered), (1, 0));
  assert_eq!(images.total_tokens, Some(14));
  assert_eq!(
    (images.input_image_tokens, images.output_image_tokens),
    (Some(3), Some(4))
  );
}

#[test]
fn active_input_without_usage_has_no_assumed_tokens_or_operations() {
  let history = History::new();
  history.record("input", "messages", 200, Some(json!({"active_image_input":true})), None);
  let images = history.activity().image_usage.unwrap();
  assert_eq!((images.requests, images.inputs), (1, 1));
  assert_eq!((images.edits, images.generations, images.variations), (0, 0, 0));
  assert_eq!((images.total_tokens, images.input_image_tokens), (None, None));
  assert_eq!((images.breakdown_reports, images.recovered), (0, 0));
}

#[test]
fn partial_modality_and_total_only_reports_preserve_existing_contributions() {
  let history = History::new();
  history.record(
    "partial",
    EDIT,
    200,
    None,
    Some(json!({
      "input": 7, "output": 3, "input_image_tokens": 4
    })),
  );
  history.capture(
    "partial",
    EDIT,
    r#"{"usage":{
    "input_tokens":7,"output_tokens":3,"total_tokens":10,
    "input_tokens_details":{"image_tokens":4,"text_tokens":3},
    "output_tokens_details":{"image_tokens":3,"text_tokens":0}
  }}"#,
  );
  history.record("total-only", EDIT, 200, None, Some(json!({"input": 7})));
  history.capture("total-only", EDIT, r#"{"usage":{"total_tokens":10}}"#);
  let day = history.activity();
  assert_eq!(
    (day.input_tokens, day.output_tokens, day.total_tokens),
    (Some(14), Some(3), Some(20))
  );
  let images = day.image_usage.unwrap();
  assert_eq!(images.total_tokens, Some(20));
  assert_eq!(
    (images.input_image_tokens, images.input_text_tokens),
    (Some(4), Some(3))
  );
  assert_eq!(
    (images.output_image_tokens, images.output_text_tokens),
    (Some(3), Some(0))
  );
  assert_eq!(images.recovered, 2);
}

#[test]
fn malformed_breakdown_cannot_cause_double_counting_of_valid_totals() {
  let history = History::new();
  history.record(
    "mixed",
    EDIT,
    200,
    None,
    Some(json!({"input":12, "output":8, "total":20, "input_image_tokens":"invalid"})),
  );
  history.capture(
    "mixed",
    EDIT,
    r#"{"usage":{"input_tokens":12,"output_tokens":8,"total_tokens":20}}"#,
  );
  let day = history.activity();
  assert_eq!(
    (day.input_tokens, day.output_tokens, day.total_tokens),
    (Some(12), Some(8), Some(20))
  );
  let images = day.image_usage.unwrap();
  assert_eq!((images.requests, images.edits, images.recovered), (1, 1, 0));
  let models = history.models();
  assert_eq!((models[0].input_tokens, models[0].output_tokens), (12, 8));
}

#[test]
fn missing_corrupt_unrelated_and_failed_captures_never_create_usage() {
  let history = History::new();
  let body = r#"{"usage":{"input_tokens":999}}"#;
  history.record("missing", "/v1/images/variations", 200, None, None);
  history.record("invalid", EDIT, 200, None, None);
  history.capture("invalid", EDIT, "{");
  history.record("wrong-route", EDIT, 200, None, None);
  history.capture("wrong-route", GENERATE, body);
  history.record("failed", GENERATE, 429, None, None);
  history.capture("failed", GENERATE, body);
  let day = history.activity();
  assert_eq!(day.requests, 4);
  assert_eq!(
    (day.input_tokens, day.output_tokens, day.total_tokens),
    (None, None, None)
  );
  let images = day.image_usage.unwrap();
  assert_eq!((images.requests, images.inputs), (4, 3));
  assert_eq!((images.edits, images.generations, images.variations), (2, 1, 1));
  assert_eq!((images.breakdown_reports, images.recovered), (0, 0));
  assert_eq!(images.input_image_tokens, None);
  let models = history.models();
  assert_eq!((models[0].input_tokens, models[0].output_tokens), (0, 0));
}
