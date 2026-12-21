//! Isolate the two directions of a recorded transcription. Only the explicit
//! audio query may read the original upload. Never follow a returned asset link.
use super::capture::{self, Capture, Selection};
use crate::database::DayConnection;
use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::FutureExt;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct RequestTranscription {
  /// An empty string is a reported empty transcript. None means unavailable.
  pub text: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct RequestTranscriptionAudio {
  pub mime_type: Option<&'static str>,
  pub data_base64: Option<String>,
}

pub fn get_request_transcription(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
) -> Result<Option<RequestTranscription>> {
  Ok(capture::load(requests_dir, day, request_id, row_id, Selection::Transcript)?.map(transcript))
}

/// Read one response from an already selected day when aggregating Trends.
pub(crate) fn transcription_text(
  conn: &DayConnection,
  request_id: &str,
  row_id: Option<i64>,
) -> Result<Option<String>> {
  Ok(capture::read(conn, request_id, row_id, Selection::Transcript)?.and_then(|capture| transcript(capture).text))
}

fn transcript(capture: Capture) -> RequestTranscription {
  let mut result: RequestTranscription = capture
    .response
    .and_then(|body| body.json_or_stream_bytes().ok())
    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    .unwrap_or_default();
  if let Some(text) = &mut result.text {
    if text.trim().is_empty() {
      text.clear();
    }
  }
  result
}

pub fn get_request_transcription_audio(
  requests_dir: &Path,
  day: &str,
  request_id: &str,
  row_id: Option<i64>,
) -> Result<Option<RequestTranscriptionAudio>> {
  let Some(capture) = capture::load(requests_dir, day, request_id, row_id, Selection::Recording)? else {
    return Ok(None);
  };
  let recording = capture
    .request
    .and_then(|body| body.multipart().ok())
    .and_then(|form| recording(form).now_or_never().flatten());
  Ok(Some(recording.unwrap_or_default()))
}

async fn recording(mut form: multer::Multipart<'_>) -> Option<RequestTranscriptionAudio> {
  let mut audio = None;
  while let Some(part) = form.next_field().await.ok()? {
    if part.name() != Some("file") {
      continue;
    }
    if audio.is_some() {
      return None;
    }
    let mime_type = match part.content_type()?.essence_str() {
      "audio/wav" | "audio/wave" | "audio/x-wav" => "audio/wav",
      "audio/mpeg" | "audio/mp3" => "audio/mpeg",
      _ => return None,
    };
    let bytes = part.bytes().await.ok()?;
    let valid = match mime_type {
      "audio/wav" => wav(&bytes),
      _ => mp3(&bytes),
    };
    if !valid {
      return None;
    }
    audio = Some(RequestTranscriptionAudio {
      mime_type: Some(mime_type),
      data_base64: Some(STANDARD.encode(bytes)),
    });
  }
  audio
}

// Check the container signature and require nonempty audio data before
// handing the bytes to the webview's decoder.
fn wav(bytes: &[u8]) -> bool {
  if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
    return false;
  }
  let mut chunks = &bytes[12..];
  let mut format = false;
  while let Some((header, body)) = chunks.split_at_checked(8) {
    let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    match &header[..4] {
      b"fmt " => format = size >= 16,
      b"data" => return format && size > 0 && size <= body.len(),
      _ => {}
    }
    // RIFF chunks are word-aligned. Check the declared length before adding
    // a pad byte so a corrupt length cannot overflow on 32-bit readers.
    let Some(rest) = body.get(size..).and_then(|tail| tail.get(size % 2..)) else {
      return false;
    };
    chunks = rest;
  }
  false
}

fn mp3(mut bytes: &[u8]) -> bool {
  // An ID3v2 tag is optional and its four size bytes are synchsafe.
  if bytes.starts_with(b"ID3") {
    let Some(header) = bytes.get(..10) else { return false };
    if header[6..].iter().any(|&b| b >= 128) {
      return false;
    }
    let size = header[6..].iter().fold(0usize, |n, &b| (n << 7) | usize::from(b));
    let footer = if header[3] == 4 && header[5] & 0x10 != 0 { 10 } else { 0 };
    let Some(frames) = bytes.get(10 + size + footer..) else {
      return false;
    };
    bytes = frames;
  }
  // MPEG sync word, valid version, Layer III, bitrate and sample rate.
  bytes.len() > 4
    && bytes[0] == 0xff
    && bytes[1] & 0xe6 == 0xe2
    && bytes[1] & 0x18 != 0x08
    && bytes[2] & 0xf0 != 0xf0
    && bytes[2] & 0x0c != 0x0c
}
