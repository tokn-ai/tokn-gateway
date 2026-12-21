//! Read the selected bodies under a single database snapshot, then release it
//! before inflating or parsing potentially large captures.
use flate2::read::MultiGzDecoder;
use rusqlite::types::ValueRef;
use rusqlite::{params_from_iter, Row};
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use tokn_core::endpoint::llm_operation;
use tokn_persistence::request_archive::{
  BODY_IS_DECODED, INBOUND_REQUEST_SLOT, INBOUND_RESPONSE_SLOT, OUTBOUND_REQUEST_SLOT, OUTBOUND_RESPONSE_SLOT,
};

use crate::database::DayConnection;
use crate::days::request_day_files;
use crate::requests::detail::request_lookup_condition;
use crate::requests::RequestOperation;
use crate::schema::RequestSchema;
use crate::Result;

// Limit both uncompressed and inflated bodies before parsing multipart data.
const MAX_DECODED_BODY_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Selection {
  Llm,
  Transcript,
  Recording,
}

pub(super) struct Capture {
  pub image_request: bool,
  pub approval_request: bool,
  pub request: Option<CapturedBody>,
  pub response: Option<CapturedBody>,
}

pub(super) fn load(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
  selection: Selection,
) -> Result<Option<Capture>> {
  let Some(day_file) = request_day_files(requests_dir)?
    .into_iter()
    .find(|file| file.day == day)
  else {
    return Ok(None);
  };
  let Some(conn) = day_file.open()? else {
    return Ok(None);
  };
  read(&conn, request_id, row_id, selection)
}

pub(super) fn read(
  conn: &DayConnection,
  request_id: &str,
  row_id: Option<i64>,
  selection: Selection,
) -> Result<Option<Capture>> {
  let schema = RequestSchema::read(conn)?;
  let request_condition = request_lookup_condition(schema, row_id.is_some());
  // Exclude the other direction from the projection as well as the body-store
  // lookup. Legacy databases may have large uploads directly in these columns.
  let mut columns = String::from("endpoint, inbound_req_url");
  if selection == Selection::Llm {
    let usage = if schema.has_params_json() { "usage_json" } else { "NULL" };
    columns.push_str(&format!(
      ", outbound_req_url, provider_id, model, {usage} AS usage_json"
    ));
  }
  if selection != Selection::Transcript {
    columns.push_str(", inbound_req_headers, inbound_req_body, outbound_req_headers, outbound_req_body");
  }
  if selection != Selection::Recording {
    columns.push_str(", inbound_resp_headers, inbound_resp_body, outbound_resp_headers, outbound_resp_body");
  }
  let mut statement = conn.prepare_cached(&format!(
    "SELECT {columns} FROM requests WHERE {request_condition} LIMIT 1"
  ))?;
  let mut values = vec![rusqlite::types::Value::Text(request_id.to_string())];
  if let Some(row_id) = row_id {
    values.push(rusqlite::types::Value::Integer(row_id));
  }
  let mut rows = statement.query(params_from_iter(values))?;
  let Some(row) = rows.next()? else {
    return Ok(None);
  };
  let operation = recorded_operation(row);
  let transcription = operation == Some(RequestOperation::Transcription);
  if transcription != matches!(selection, Selection::Transcript | Selection::Recording) {
    return Ok(None);
  }
  let request = if selection == Selection::Transcript {
    None
  } else {
    read_body(conn, request_id, row, REQUEST_SLOTS)?
  };
  let response = if selection == Selection::Recording {
    None
  } else {
    read_body(conn, request_id, row, RESPONSE_SLOTS)?
  };
  Ok(Some(Capture {
    image_request: selection == Selection::Llm && is_image_request(row),
    approval_request: operation == Some(RequestOperation::Approval),
    request,
    response,
  }))
}

const REQUEST_SLOTS: [(u8, &str, &str); 2] = [
  (INBOUND_REQUEST_SLOT, "inbound_req_headers", "inbound_req_body"),
  (OUTBOUND_REQUEST_SLOT, "outbound_req_headers", "outbound_req_body"),
];

const RESPONSE_SLOTS: [(u8, &str, &str); 2] = [
  (INBOUND_RESPONSE_SLOT, "inbound_resp_headers", "inbound_resp_body"),
  (OUTBOUND_RESPONSE_SLOT, "outbound_resp_headers", "outbound_resp_body"),
];

fn recorded_operation(row: &Row<'_>) -> Option<RequestOperation> {
  let text = |column: &str| row.get_ref(column).ok()?.as_str().ok();
  RequestOperation::from_metadata(text("endpoint"), text("model"), text("inbound_req_url"))
}

/// Trends needs just one direction. The other may contain the entire conversation
/// or a large collection of Web results, even on days with inline captures.
pub(super) fn operation_body(
  conn: &DayConnection,
  id: &str,
  operation: RequestOperation,
) -> Result<Option<CapturedBody>> {
  let (sql, slots) = match operation {
    RequestOperation::Approval => (
      "SELECT endpoint, model, inbound_req_url, inbound_resp_headers, inbound_resp_body, outbound_resp_headers, outbound_resp_body
       FROM requests WHERE request_id = ?1 LIMIT 2",
      RESPONSE_SLOTS,
    ),
    RequestOperation::Web => (
      "SELECT endpoint, model, inbound_req_url, inbound_req_headers, inbound_req_body, outbound_req_headers, outbound_req_body
       FROM requests WHERE request_id = ?1 LIMIT 2",
      REQUEST_SLOTS,
    ),
    RequestOperation::Transcription | RequestOperation::Text => return Ok(None),
  };
  let mut stmt = conn.prepare_cached(sql)?;
  let mut rows = stmt.query([id])?;
  let Some(row) = rows.next()? else { return Ok(None) };
  if recorded_operation(row) != Some(operation) {
    return Ok(None);
  }
  // A corrupt object or missing delta parent should affect only that request.
  // Surface database and file-access failures so the day can be retried.
  let body = match read_body(conn, id, row, slots) {
    Err(error) if corrupt_body(&error) => return Ok(None),
    result => result?,
  };
  // Old schemas allowed duplicate IDs. A usage row cannot disambiguate them.
  Ok(if rows.next()?.is_none() { body } else { None })
}

fn corrupt_body(error: &crate::Error) -> bool {
  use crate::Error::{Database, Io};
  use std::io::ErrorKind;
  use tokn_persistence::Error as StoreError;

  match error {
    Io { source }
    | Database {
      source: StoreError::Io { source },
    } => {
      matches!(source.kind(), ErrorKind::InvalidData | ErrorKind::UnexpectedEof)
    }
    Database {
      source: StoreError::Sqlite { source },
    } => matches!(source, rusqlite::Error::QueryReturnedNoRows),
    _ => false,
  }
}

// Trends already knows the request ID and operation. Never load the prompt
// or source images to recover a missing provider usage report.
pub(super) fn image_response(conn: &DayConnection, id: &str, operation: &str) -> Result<Option<CapturedBody>> {
  let mut stmt = conn.prepare_cached(
    "SELECT endpoint, inbound_resp_headers, inbound_resp_body, outbound_resp_headers, outbound_resp_body
     FROM requests WHERE request_id = ?1 LIMIT 1",
  )?;
  let mut rows = stmt.query([id])?;
  let Some(row) = rows.next()? else { return Ok(None) };
  let endpoint = row.get_ref(0)?.as_str().ok();
  if llm_operation(endpoint, None, true, None, None) != Some(operation) {
    return Ok(None);
  }
  read_body(conn, id, row, RESPONSE_SLOTS)
}

fn is_image_request(row: &Row<'_>) -> bool {
  let text = |column: &str| row.get_ref(column).ok()?.as_str().ok();
  let usage = text("usage_json").and_then(|raw| serde_json::from_str::<Value>(raw).ok());
  let operation = llm_operation(
    text("endpoint"),
    usage.as_ref().and_then(|usage| usage["kind"].as_str()),
    [text("model"), text("provider_id")]
      .into_iter()
      .flatten()
      .any(|s| !s.trim().is_empty()),
    text("inbound_req_url"),
    text("outbound_req_url"),
  );
  matches!(
    operation,
    Some("images_edits" | "images_generations" | "images_variations")
  )
}

pub(super) struct CapturedBody {
  headers: Value,
  bytes: Vec<u8>,
  decoded: bool,
}

// Prefer the client capture, falling back to the provider when necessary.
// Do not make a second copy of a multi-megabyte image in the unused direction.
fn read_body(
  conn: &DayConnection,
  request_id: &str,
  row: &Row<'_>,
  candidates: [(u8, &str, &str); 2],
) -> Result<Option<CapturedBody>> {
  for (slot, headers, body) in candidates {
    let (bytes, flags) = match conn.read_body(request_id, slot)? {
      Some(stored) => stored,
      None => (sql_bytes(row.get_ref(body)?).to_vec(), 0),
    };
    if !bytes.is_empty() {
      return Ok(Some(CapturedBody {
        headers: serde_json::from_slice(sql_bytes(row.get_ref(headers)?)).unwrap_or_default(),
        bytes,
        decoded: flags & BODY_IS_DECODED != 0,
      }));
    }
  }
  Ok(None)
}

fn sql_bytes(value: ValueRef<'_>) -> &[u8] {
  match value {
    ValueRef::Text(value) | ValueRef::Blob(value) => value,
    _ => &[],
  }
}

impl CapturedBody {
  pub(super) fn multipart(self) -> std::result::Result<multer::Multipart<'static>, String> {
    let content_type = header_str(&self.headers, "content-type").unwrap_or_default();
    let boundary = multer::parse_boundary(content_type).map_err(|_| "invalid multipart boundary")?;
    Ok(super::multipart::form(self.decode()?, boundary))
  }

  pub(super) fn request_json(self, image_request: bool) -> std::result::Result<Value, String> {
    let content_type = header_str(&self.headers, "content-type").unwrap_or_default();
    if image_request
      && content_type
        .split(';')
        .next()
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("multipart/form-data"))
    {
      return super::multipart::image_request(self.multipart()?);
    }
    serde_json::from_slice(&self.decode()?).map_err(|error| error.to_string())
  }

  pub(super) fn json_or_stream_bytes(mut self) -> std::result::Result<Vec<u8>, String> {
    // Inline captures from earlier gateways can retain a wire encoding
    // header even when the stored JSON or event stream is already decoded.
    let raw = self.bytes.trim_ascii_start();
    self.decoded |= [b"{".as_slice(), b"data:", b"event:", b"id:", b"retry:", b":"]
      .iter()
      .any(|prefix| raw.starts_with(prefix));
    self.decode()
  }

  fn decode(self) -> std::result::Result<Vec<u8>, String> {
    let encoding = if self.decoded {
      String::new()
    } else {
      header_str(&self.headers, "content-encoding")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
    };
    match encoding.as_str() {
      "" | "identity" if self.bytes.len() as u64 <= MAX_DECODED_BODY_BYTES => Ok(self.bytes),
      "" | "identity" => Err(format!("decoded body exceeds {MAX_DECODED_BODY_BYTES} bytes")),
      "gzip" => bounded_read(MultiGzDecoder::new(self.bytes.as_slice())),
      "zstd" => {
        let mut decoder = zstd::stream::read::Decoder::new(self.bytes.as_slice()).map_err(|error| error.to_string())?;
        decoder.window_log_max(26).map_err(|error| error.to_string())?;
        bounded_read(decoder)
      }
      other => Err(format!("unsupported content encoding {other}")),
    }
  }
}

fn bounded_read(reader: impl Read) -> std::result::Result<Vec<u8>, String> {
  let mut output = Vec::new();
  reader
    .take(MAX_DECODED_BODY_BYTES + 1)
    .read_to_end(&mut output)
    .map_err(|error| error.to_string())?;
  if output.len() as u64 > MAX_DECODED_BODY_BYTES {
    return Err(format!("decoded body exceeds {MAX_DECODED_BODY_BYTES} bytes"));
  }
  Ok(output)
}

fn header_str<'a>(headers: &'a Value, name: &str) -> Option<&'a str> {
  headers
    .as_object()?
    .iter()
    .find(|(key, _)| key.eq_ignore_ascii_case(name))
    .and_then(|(_, value)| value.as_str())
}
