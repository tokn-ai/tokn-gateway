use super::support::write_request;
use crate::{get_request_llm_summary, get_request_transcription, get_request_transcription_audio};
use base64::{engine::general_purpose::STANDARD, Engine};
use bytes::Bytes;
use rusqlite::{params, Connection};
use serde_json::json;
use time::macros::date;
use tokn_core::{
  endpoint::{RequestEndpoint, TRANSCRIPTION_PATH},
  headers::HeaderMap,
};
use tokn_maintenance::{archive_requests_once, migrate_request_archives, ArchiveFormat};
use tokn_persistence::{requests::open_day_db, RequestEventHandler};

const DAY: &str = "2000-01-01";
const TS: i64 = 946_684_800_000;
const ID: &str = "capture";
const FORM: &str = "multipart/form-data; boundary=upload";
const WAV: &[u8] =
  b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\x00\x7d\0\0\x02\0\x10\0data\x02\0\0\0\x01\x02";

fn form(name: &str, mime: &str, data: &[u8]) -> Vec<u8> {
  let mut body = format!(
    "--upload\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\nignored\r\n\
     --upload\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"clip\"\r\n\
     Content-Type: {mime}\r\n\r\n"
  )
  .into_bytes();
  body.extend_from_slice(data);
  body.extend_from_slice(b"\r\n--upload--\r\n");
  body
}

#[test]
fn transcript_and_audio_are_separate_across_live_and_archived_body_stores() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path();
  let db = path.join(format!("{DAY}.db"));
  let mut handler = RequestEventHandler::new(path.to_owned()).unwrap();
  handler
    .on_started(ID, 0, TS, Some(&RequestEndpoint::CustomPath(TRANSCRIPTION_PATH.into())))
    .unwrap();
  let mut headers = HeaderMap::new();
  headers.insert("content-type", FORM);
  let upload = Bytes::from(form("file", "audio/wav", WAV));
  handler
    .on_extract(ID, 0, "unknown", false, None, None, None, &headers, &upload)
    .unwrap();
  let mut headers = HeaderMap::new();
  headers.insert("content-encoding", "zstd");
  let response = br#"{"text":"A short recording.","asset_pointer":"ignored","asset_ttl":"ignored"}"#;
  let compressed = Bytes::from(zstd::stream::encode_all(&response[..], 0).unwrap());
  handler.on_convert_response(ID, 0, 200, &headers, &compressed).unwrap();
  handler.on_completed(ID, 0, TS + 200).unwrap();
  drop(handler);

  let check = || {
    let transcript = get_request_transcription(path, DAY, ID, Some(1)).unwrap().unwrap();
    assert_eq!(
      serde_json::to_value(transcript).unwrap(),
      json!({"text":"A short recording."})
    );
    let audio = get_request_transcription_audio(path, DAY, ID, Some(1))
      .unwrap()
      .unwrap();
    assert_eq!(
      serde_json::to_value(audio).unwrap(),
      json!({
        "mime_type": "audio/wav",
        "data_base64": STANDARD.encode(WAV),
      })
    );
    assert!(get_request_llm_summary(path, DAY, ID, None).unwrap().is_none());
    assert!(get_request_transcription_audio(path, DAY, ID, Some(2))
      .unwrap()
      .is_none());
    assert!(get_request_transcription(path, DAY, "other", Some(1))
      .unwrap()
      .is_none());
  };
  let before = std::fs::read(&db).unwrap();
  check();
  assert_eq!(before, std::fs::read(&db).unwrap());
  archive_requests_once(path, date!(2000 - 01 - 10), 1, ArchiveFormat::Zstd).unwrap();
  std::fs::remove_file(&db).unwrap();
  check();
  migrate_request_archives(path, Some("pack.zst"), true).unwrap();
  std::fs::remove_file(db.with_extension("db.zstd")).unwrap();
  check();
}

#[test]
fn malformed_or_absent_captures_are_not_reported_as_empty_transcripts() {
  let dir = tempfile::tempdir().unwrap();
  write_request(dir.path(), DAY, ID, TS, None, None);
  let db = open_day_db(&dir.path().join(format!("{DAY}.db"))).unwrap();
  db.execute("UPDATE request_connection SET endpoint = ?1", [TRANSCRIPTION_PATH])
    .unwrap();
  let text = || {
    get_request_transcription(dir.path(), DAY, ID, None)
      .unwrap()
      .unwrap()
      .text
  };
  for body in [
    None,
    Some("broken"),
    Some(r#"{"asset_pointer":"other"}"#),
    Some(r#"{"text":true}"#),
  ] {
    db.execute("UPDATE request_downstream SET inbound_resp_body = ?1", [body])
      .unwrap();
    assert_eq!(text(), None);
  }
  db.execute(
    r#"UPDATE request_downstream SET inbound_resp_headers='{"content-encoding":"zstd"}', inbound_resp_body='{"text":"  "}'"#,
    [],
  ).unwrap();
  assert_eq!(text().as_deref(), Some(""));

  // A broken request object must never be read when loading the transcript.
  db.execute(
    "INSERT INTO body_objects(hash, depth, size, payload) VALUES (zeroblob(32), 0, 1, X'00')",
    [],
  )
  .unwrap();
  db.execute("INSERT INTO request_bodies VALUES (?1, 0, zeroblob(32), 0)", [ID])
    .unwrap();
  assert_eq!(text().as_deref(), Some(""));
  assert!(get_request_transcription_audio(dir.path(), DAY, ID, None).is_err());
}

#[test]
fn audio_requires_a_complete_file_part_matching_the_allowed_mime_and_signature() {
  let dir = tempfile::tempdir().unwrap();
  write_request(dir.path(), DAY, ID, TS, None, None);
  let db = open_day_db(&dir.path().join(format!("{DAY}.db"))).unwrap();
  let load = |body: Vec<u8>| {
    db.execute(
      "UPDATE request_downstream SET inbound_req_headers = ?1, inbound_req_body = ?2",
      params![json!({"Content-Type": FORM}).to_string(), body],
    )
    .unwrap();
    get_request_transcription_audio(dir.path(), DAY, ID, None).unwrap()
  };
  assert!(load(form("file", "audio/wav", WAV)).is_none());
  assert!(get_request_transcription(dir.path(), DAY, ID, None).unwrap().is_none());
  db.execute(
    "UPDATE request_downstream SET inbound_req_url = ?1",
    [TRANSCRIPTION_PATH],
  )
  .unwrap();

  let mut truncated = form("file", "audio/wav", WAV);
  truncated.truncate(truncated.len() - 11);
  for body in [
    truncated,
    form("other", "audio/wav", WAV),
    form("file", "text/plain", WAV),
    form("file", "audio/mpeg", WAV),
    form("file", "audio/wav", b"RIFF1234WAVE"),
    form("file", "audio/wav", &WAV[..WAV.len() - 1]),
    form("file", "audio/mpeg", b"ID3\x04\0\0\0\0\0\0"),
  ] {
    assert_eq!(
      serde_json::to_value(load(body).unwrap()).unwrap(),
      json!({"mime_type":null, "data_base64":null})
    );
  }
  let mut frame = vec![0xff, 0xfb, 0x90, 0x64];
  frame.resize(417, 0);
  let tagged = [b"ID3\x04\0\0\0\0\0\x02\0\0".as_slice(), &frame].concat();
  for data in [frame, tagged] {
    let audio = load(form("file", "audio/mpeg", &data)).unwrap();
    assert_eq!(audio.mime_type, Some("audio/mpeg"));
    assert_eq!(audio.data_base64, Some(STANDARD.encode(data)));
  }
}

#[test]
fn duplicate_legacy_request_ids_load_the_selected_row_only() {
  let dir = tempfile::tempdir().unwrap();
  let db = Connection::open(dir.path().join(format!("{DAY}.db"))).unwrap();
  for migration in &tokn_persistence::requests::MIGRATIONS[..2] {
    db.execute_batch(migration.sql).unwrap();
  }
  db.execute_batch(
    "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, name TEXT, applied_ts INTEGER);
     INSERT INTO schema_migrations VALUES(2, 'legacy', 0);",
  )
  .unwrap();
  for (index, data) in [(1, b"bad".as_slice()), (2, WAV)] {
    db.execute(
      "INSERT INTO requests (id, ts, session_id, endpoint, account_id, provider_id, model, initiator,
       status, stream, latency_ms, inbound_req_headers, inbound_req_body, outbound_resp_body, request_id)
       VALUES (?1, 946684800, 'one', ?2, 'test', 'provider', 'unknown', 'user', 200, 0, 10, ?3, ?4, ?5, ?6)",
      params![
        index,
        TRANSCRIPTION_PATH,
        json!({"content-type":FORM}).to_string(),
        form("file", "audio/wav", data),
        json!({"text":index.to_string()}).to_string(),
        ID
      ],
    )
    .unwrap();
  }
  for index in [1, 2] {
    let data = get_request_transcription_audio(dir.path(), DAY, ID, Some(index))
      .unwrap()
      .unwrap();
    assert_eq!(data.mime_type.is_some(), index == 2);
    let result = get_request_transcription(dir.path(), DAY, ID, Some(index))
      .unwrap()
      .unwrap();
    assert_eq!(result.text, Some(index.to_string()));
  }
}
