//! Inspect a private copy of an encoded response. The relay and recording
//! stages keep the original headers and bytes, even on a decoder failure.

use flate2::read::{MultiGzDecoder, ZlibDecoder};
use std::io::Read;
use tokn_convert::sse::Decoder;
use tokn_convert::usage::observed_usage_json;
use tokn_core::usage::Usage;
use tokn_headers::HeaderMap;

// Match the default response capture budget, including on unbounded relays.
// Observing a token count must never permit unbounded decompression.
pub(crate) const MAX_USAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
  Identity,
  Gzip,
  Deflate,
  Brotli,
  Zstd,
  Unsupported,
}

impl Encoding {
  pub(crate) fn from_headers(headers: &HeaderMap) -> Self {
    let mut codings = headers
      .get_all("content-encoding")
      .flat_map(|value| value.as_str().split(','))
      .map(str::trim)
      .filter(|token| !token.is_empty() && !token.eq_ignore_ascii_case("identity"));
    let Some(coding) = codings.next() else {
      return Self::Identity;
    };
    if codings.next().is_some() {
      return Self::Unsupported;
    }
    match coding.to_ascii_lowercase().as_str() {
      "gzip" => Self::Gzip,
      "deflate" => Self::Deflate,
      "br" => Self::Brotli,
      "zstd" => Self::Zstd,
      _ => Self::Unsupported,
    }
  }

  pub(crate) fn decode(self, wire: &[u8], limit: usize) -> Option<Vec<u8>> {
    let limit = limit.min(MAX_USAGE_BYTES);
    if wire.len() > MAX_USAGE_BYTES {
      return None;
    }
    let reader: Box<dyn Read + '_> = match self {
      Self::Identity | Self::Unsupported => return None,
      Self::Gzip => Box::new(MultiGzDecoder::new(wire)),
      Self::Deflate => Box::new(ZlibDecoder::new(wire)),
      Self::Brotli => Box::new(brotli::Decompressor::new(wire, 8192)),
      Self::Zstd => {
        let mut decoder = zstd::Decoder::with_buffer(wire).ok()?;
        decoder
          .window_log_max(limit.max(1024).next_power_of_two().ilog2())
          .ok()?;
        Box::new(decoder)
      }
    };
    let mut output = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut output).ok()?;
    (output.len() <= limit).then_some(output)
  }

  /// Reuse the completed stream capture. Encoded chunks have no independent
  /// SSE boundaries, and the original stream must keep flowing to the client.
  pub(crate) fn observe_sse(self, wire: &[u8], limit: usize, mut emit: impl FnMut(Usage)) -> Option<Vec<u8>> {
    let decoded = self.decode(wire, limit)?;
    let mut decoder = Decoder::new(limit);
    for &byte in &decoded {
      if let Some(record) = decoder.push(byte).ok()? {
        if let Some(usage) = observed_usage_json(record.data.as_bytes()) {
          emit(usage);
        }
      }
    }
    Some(decoded)
  }
}

pub(crate) fn buffered(headers: &HeaderMap, wire: &[u8], limit: usize) -> Option<Usage> {
  let encoding = Encoding::from_headers(headers);
  if encoding == Encoding::Identity {
    return observed_usage_json(wire);
  }
  // An opaque proxy also transports files, HTML, and media. Never inflate
  // those just to look for usage. Some providers omit Content-Type.
  if let Some(header) = headers.get("content-type") {
    let mime = header.as_str().split(';').next()?.trim().to_ascii_lowercase();
    if mime != "application/json" && !mime.ends_with("+json") {
      return None;
    }
  }
  observed_usage_json(&encoding.decode(wire, limit)?)
}

#[cfg(test)]
mod tests {
  use super::*;
  use flate2::{read::ZlibEncoder, Compression};

  const JSON: &[u8] = br#"{"usage":{"input_tokens":17,"output_tokens":5,"total_tokens":22}}"#;

  fn encode(mut reader: impl Read) -> Vec<u8> {
    let mut wire = Vec::new();
    reader.read_to_end(&mut wire).unwrap();
    wire
  }

  #[test]
  fn response_codings_observe_usage_only_within_the_decoded_budget() {
    for (coding, wire) in [
      ("GZIP", encode(flate2::read::GzEncoder::new(JSON, Compression::fast()))),
      ("deflate", encode(ZlibEncoder::new(JSON, Compression::fast()))),
      ("br", encode(brotli::CompressorReader::new(JSON, 4096, 1, 18))),
      ("zstd", zstd::encode_all(JSON, 0).unwrap()),
    ] {
      let mut headers = HeaderMap::new();
      headers.insert("content-type", "application/vnd.test+json; charset=utf-8");
      headers.insert("content-encoding", coding);
      assert_eq!(
        buffered(&headers, &wire, MAX_USAGE_BYTES).unwrap().total_tokens,
        Some(22)
      );
      assert_eq!(buffered(&headers, &wire, JSON.len() - 1), None);
    }
  }

  #[test]
  fn skip_non_json_incomplete_unsupported_and_stacked_encodings() {
    let wire = encode(flate2::read::GzEncoder::new(JSON, Compression::fast()));
    let mut headers = HeaderMap::new();
    headers.insert("content-encoding", "gzip");
    assert_eq!(buffered(&headers, &wire, JSON.len()).unwrap().total_tokens, Some(22));
    assert_eq!(buffered(&headers, &wire[..wire.len() - 1], MAX_USAGE_BYTES), None);
    headers.insert("content-type", "image/png");
    assert_eq!(buffered(&headers, &wire, MAX_USAGE_BYTES), None);
    headers.insert("content-type", "application/json");
    headers.append("content-encoding", "br");
    assert_eq!(buffered(&headers, &wire, MAX_USAGE_BYTES), None);
    headers.insert("content-encoding", "gzip, zstd");
    assert_eq!(buffered(&headers, &wire, MAX_USAGE_BYTES), None);
    headers.insert("content-encoding", "unknown");
    assert_eq!(buffered(&headers, JSON, MAX_USAGE_BYTES), None);
  }
}
