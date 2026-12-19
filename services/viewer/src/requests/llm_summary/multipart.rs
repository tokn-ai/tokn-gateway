//! Read recorded form uploads from bounded in-memory capture data.
//! Filenames, arbitrary form fields and part headers stay out of the viewer.
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{stream, FutureExt};
use multer::Multipart;
use serde_json::{json, Value};
use std::convert::Infallible;

pub(super) fn form(bytes: Vec<u8>, boundary: String) -> Multipart<'static> {
  // The full, size-limited capture is already in memory. There is no I/O or
  // runtime to drive, including when the viewer is called synchronously.
  let body = stream::iter([Ok::<_, Infallible>(bytes)]);
  Multipart::new(body, boundary)
}

pub(super) fn image_request(form: Multipart<'_>) -> Result<Value, String> {
  parse(form)
    .now_or_never()
    .ok_or("incomplete multipart image request")?
    .map_err(|err| err.to_string())
}

async fn parse(mut form: Multipart<'_>) -> Result<Value, &'static str> {
  const INVALID: &str = "invalid or incomplete multipart image request";
  let mut request = json!({});
  let mut images = Vec::new();
  while let Some(field) = form.next_field().await.map_err(|_| INVALID)? {
    let Some(name) = field.name().map(str::to_owned) else {
      continue;
    };
    match name.as_str() {
      "image" | "image[]" | "images" | "images[]" | "mask" => {
        if images.len() >= super::images::MAX_IMAGE_ITEMS {
          return Err("too many multipart images");
        }
        let bytes = field.bytes().await.map_err(|_| INVALID)?;
        let image = json!({ "b64_json": STANDARD.encode(bytes) });
        if name == "mask" {
          request["mask"] = image;
        } else {
          images.push(image);
        }
      }
      "prompt" | "model" | "quality" | "background" | "size" | "output_format" | "n" if field.file_name().is_none() => {
        let bytes = field.bytes().await.map_err(|_| INVALID)?;
        if let Ok(text) = std::str::from_utf8(&bytes) {
          if name == "n" {
            request["n"] = json!(text.parse::<u64>().ok());
          } else {
            request[name] = Value::String(text.to_owned());
          }
        }
      }
      _ => {}
    }
  }
  request["images"] = Value::Array(images);
  Ok(request)
}
