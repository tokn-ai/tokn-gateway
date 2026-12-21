use rusqlite::{params, ToSql};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokn_persistence::requests::open_day_db;

use super::support::write_request;
use crate::{get_request_llm_message, get_request_llm_summary, LlmRequestContentSummary};

const DAY: &str = "2026-07-14";
const ID: &str = "images";

fn capture(endpoint: &str, request: impl ToSql, response: impl ToSql) -> TempDir {
  let dir = tempfile::tempdir().unwrap();
  write_request(dir.path(), DAY, ID, 1_784_444_800_000, None, Some("test"));
  let db = open_day_db(&dir.path().join(format!("{DAY}.db"))).unwrap();
  db.execute("UPDATE request_connection SET endpoint = ?1", [endpoint])
    .unwrap();
  db.execute(
    "UPDATE request_downstream SET inbound_req_url = ?1, inbound_req_body = ?2, inbound_resp_body = ?3",
    params![endpoint, request, response],
  )
  .unwrap();
  dir
}

fn summary(dir: &TempDir) -> LlmRequestContentSummary {
  get_request_llm_summary(dir.path(), DAY, ID, None).unwrap().unwrap()
}

fn item(dir: &TempDir, index: usize) -> Value {
  let detail = get_request_llm_message(dir.path(), DAY, ID, None, index)
    .unwrap()
    .unwrap();
  assert_eq!(detail.index, index);
  detail.value
}

#[test]
fn image_usage_accepts_sparse_stored_fields_and_preserves_explicit_zero() {
  let usage: crate::ImageUsage = serde_json::from_value(json!({
    "kind": "responses", "input": 7, "output": 3, "total": 10,
    "input_image_tokens": 5, "output_text_tokens": 0
  }))
  .unwrap();
  assert_eq!(
    serde_json::to_value(usage).unwrap(),
    json!({
      "input_tokens": 7, "output_tokens": 3, "total_tokens": 10,
      "input_image_tokens": 5, "output_text_tokens": 0
    })
  );
}

#[test]
fn edit_indexes_its_sources_mask_and_results_without_exposing_image_data() {
  let request = json!({
    "model": "gpt-image-2", "prompt": "Add a cloud", "size": "auto", "quality": "high", "background": "auto", "n": 2,
    "images": [{"image_url": "data:image/png;base64,AAEC"}, {"image_url": "https://example.invalid/source"}],
    "mask": {"file_id": "mask-id"}
  });
  let response = json!({
    "model": "gpt-image-2", "size": "1280x960", "quality": "high", "background": "opaque", "output_format": "png",
    "data": [{"b64_json": "AwQF", "revised_prompt": "Add a white cloud"}, {"url": "https://example.invalid/result"}],
    "usage": {
      "input_tokens": 12, "output_tokens": 20, "total_tokens": 32,
      "input_tokens_details": {"image_tokens": 9, "text_tokens": 3},
      "output_tokens_details": {"image_tokens": 20, "text_tokens": 0}
    }
  });
  let dir = capture(
    "/proxy/images/edits/?private",
    request.to_string(),
    response.to_string(),
  );
  let summary = summary(&dir);
  assert!(summary.warning.is_none());
  let kinds: Vec<_> = summary.messages.iter().map(|item| item.kind.as_str()).collect();
  assert_eq!(
    kinds,
    [
      "image_input",
      "image_input",
      "image_mask",
      "image_output",
      "image_output"
    ]
  );
  assert_eq!(summary.messages[3].preview.as_deref(), Some("Add a white cloud"));
  let serialized = serde_json::to_value(&summary).unwrap();
  assert_eq!(
    serialized["image_request"],
    json!({
      "model": "gpt-image-2", "prompt": "Add a cloud", "prompt_truncated": false, "size": "auto",
      "quality": "high", "background": "auto", "n": 2,
      "response": {
        "model": "gpt-image-2", "size": "1280x960", "quality": "high", "background": "opaque", "output_format": "png"
      },
      "usage": {
        "input_tokens": 12, "output_tokens": 20, "total_tokens": 32,
        "input_image_tokens": 9, "input_text_tokens": 3, "output_image_tokens": 20, "output_text_tokens": 0
      }
    })
  );
  let text = serialized.to_string();
  for private in ["data:image", "AAEC", "AwQF", "example.invalid", "mask-id", "private"] {
    assert!(!text.contains(private));
  }
  for (index, expected) in [
    &request["images"][0],
    &request["images"][1],
    &request["mask"],
    &response["data"][0],
    &response["data"][1],
  ]
  .into_iter()
  .enumerate()
  {
    assert_eq!(summary.messages[index].index, index);
    assert_eq!(item(&dir, index), *expected);
  }
  assert!(get_request_llm_message(dir.path(), DAY, ID, None, 5).unwrap().is_none());
}

#[test]
fn direct_image_stream_indexes_only_the_completed_result_and_decodes_captured_wire_bytes() {
  let stream = [
    r#"data: {"type":"image_generation.partial_image","b64_json":"preview"}"#,
    r#"data:{"type":"image_generation.completed","b64_json":"final","output_format":"webp","usage":{"total_tokens":31}}"#,
    "data: [DONE]",
  ].join("\n\n");
  let wire = zstd::stream::encode_all(stream.as_bytes(), 0).unwrap();
  let dir = capture("images_generations", r#"{"prompt":"A skyline"}"#, wire);
  open_day_db(&dir.path().join(format!("{DAY}.db")))
    .unwrap()
    .execute(
      r#"UPDATE request_downstream SET inbound_resp_headers = '{"Content-Encoding":"zstd"}'"#,
      [],
    )
    .unwrap();
  let summary = summary(&dir);
  assert!(summary.warning.is_none());
  let info = summary.image_request.unwrap();
  assert_eq!(info.prompt.as_deref(), Some("A skyline"));
  assert_eq!(info.response.unwrap().output_format.as_deref(), Some("webp"));
  assert_eq!(info.usage.unwrap().total_tokens, Some(31));
  assert_eq!(summary.messages.len(), 1);
  assert_eq!(summary.messages[0].kind, "image_output");
  assert_eq!(item(&dir, 0)["b64_json"], "final");
}

#[test]
fn missing_or_unsupported_input_does_not_hide_an_already_decoded_result() {
  let dir = capture(
    "/v1/images/variations",
    b"binary",
    r#"{"data":[{"b64_json":"result"}]}"#,
  );
  open_day_db(&dir.path().join(format!("{DAY}.db")))
    .unwrap()
    .execute(
      r#"UPDATE request_downstream SET inbound_req_headers = '{"content-type":"multipart/form-data; boundary=example"}',
       inbound_resp_headers = '{"content-encoding":"gzip"}'"#,
      [],
    )
    .unwrap();
  let summary = summary(&dir);
  assert!(summary.warning.unwrap().contains("multipart"));
  assert_eq!(summary.messages[0].kind, "image_output");
  assert_eq!(item(&dir, 0)["b64_json"], "result");
}

#[test]
fn responses_stream_combines_image_calls_without_repeating_the_terminal_copy() {
  let image = json!({"type":"image_generation_call","id":"ig-1","result":"image-bytes","revised_prompt":"A tree"});
  let message = json!({"type":"message","role":"assistant","content":"Done"});
  let final_only = json!({"type":"image_generation_call","id":"ig-2","status":"completed","result":"second"});
  let stream = [
    json!({"type":"response.image_generation_call.partial_image","partial_image_b64":"partial"}),
    json!({"type":"response.output_item.done","output_index":1,"item":image}),
    json!({"type":"response.completed","response":{"output":[message,image,final_only]}}),
  ]
  .into_iter()
  .map(|event| format!("data: {event}\n\n"))
  .collect::<String>();
  let dir = capture(
    "responses",
    r#"{"input":"Draw a tree","tools":[{"type":"image_generation"}]}"#,
    stream,
  );
  open_day_db(&dir.path().join(format!("{DAY}.db")))
    .unwrap()
    .execute(
      r#"UPDATE request_downstream SET inbound_resp_headers = '{"content-encoding":"zstd"}'"#,
      [],
    )
    .unwrap();
  let summary = summary(&dir);
  assert!(summary.warning.is_none());
  assert!(summary.image_request.is_none());
  assert_eq!(summary.messages.len(), 4);
  assert_eq!(summary.messages[0].preview.as_deref(), Some("Draw a tree"));
  assert_eq!(summary.messages[1].preview.as_deref(), Some("Done"));
  assert_eq!(summary.messages[2].preview.as_deref(), Some("A tree"));
  assert_eq!(summary.messages[2].image_count, Some(1));
  assert_eq!(summary.messages[3].preview.as_deref(), Some("completed"));
  assert!(!serde_json::to_string(&summary).unwrap().contains("image-bytes"));
  assert_eq!(item(&dir, 2), image);
  assert_eq!(item(&dir, 3), final_only);
}

#[test]
fn partial_terminal_image_list_keeps_the_preceding_message() {
  let stream = concat!(
    "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"content\":\"Text\"}}\n\n",
    "data: {\"type\":\"response.output_item.done\",\"output_index\":1,\"item\":{\"type\":\"image_generation_call\",\"id\":\"ig\",\"result\":null}}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"output\":[{\"type\":\"image_generation_call\",\"id\":\"ig\",\"result\":\"png\"}]}}\n\n"
  );
  let dir = capture("responses", "{}", stream);
  let summary = summary(&dir);
  assert_eq!(summary.messages.len(), 2);
  assert_eq!(summary.messages[0].preview.as_deref(), Some("Text"));
  assert_eq!(item(&dir, 1)["result"], "png");
}

#[test]
fn mixed_messages_keep_text_previews_and_count_images_without_serializing_them() {
  let message = json!({"role":"user","content":[
    {"type":"input_text","text":"Compare"},
    {"type":"input_image","image_url":"data:image/png;base64,AAEC"},
    {"type":"image_url","image_url":{"url":"https://example.invalid/private"}},
    {"type":"tool_result","content":[{"type":"image","source":{"type":"base64","data":"AQID"}}]}
  ]});
  let request = json!({"input":[message, {"role":"user","content":"Text only"}]});
  let response = json!({"output":[{"type":"image_generation_call", "result":"AwQF"}]});
  let dir = capture("responses", request.to_string(), response.to_string());
  let summary = summary(&dir);
  let text = serde_json::to_string(&summary).unwrap();
  for private in ["AAEC", "AQID", "private", "AwQF"] {
    assert!(!text.contains(private));
  }
  assert_eq!(summary.messages[0].image_count, Some(3));
  assert_eq!(summary.messages[0].preview.as_deref(), Some("Compare"));
  assert_eq!(summary.messages[1].image_count, None);
  assert_eq!(summary.messages[2].kind, "image_generation_call");
  assert_eq!(item(&dir, 0), message);
}

#[test]
fn tool_screenshots_are_counted_without_embedding_the_image_in_the_summary() {
  let screenshot = json!({"type":"computer_call_output","call_id":"capture","output":{
    "type":"computer_screenshot","image_url":"data:image/png;base64,AAEC"
  }});
  let request = json!({"input":[
    {"type":"computer_call","call_id":"capture","action":{"type":"screenshot"}},
    screenshot,
    {"type":"function_call_output","call_id":"read","output":[
      {"type":"input_image","image_url":"data:image/png;base64,AQID"},
      {"type":"input_image","file_id":"local-image"}
    ]},
    {"type":"computer_call_output","call_id":"empty","output":{"type":"computer_screenshot"}}
  ]});
  let dir = capture("responses", request.to_string(), "{}");
  let summary = summary(&dir);
  assert_eq!(summary.messages.len(), 4);
  assert_eq!(summary.messages[0].role, "assistant");
  assert_eq!(summary.messages[1].role, "tool");
  assert_eq!(summary.messages[1].image_count, Some(1));
  assert_eq!(summary.messages[2].image_count, Some(2));
  assert_eq!(summary.messages[3].image_count, None);
  let serialized = serde_json::to_string(&summary).unwrap();
  for private in ["AAEC", "AQID", "local-image"] {
    assert!(!serialized.contains(private));
  }
  assert_eq!(item(&dir, 1), screenshot);
}

#[test]
fn large_inputs_use_the_default_capture_budget_but_decoding_remains_bounded() {
  let input = format!(r#"{{"image":"{}"}}"#, "A".repeat(8 * 1024 * 1024));
  let oversized = zstd::stream::encode_all(&b" ".repeat(10 * 1024 * 1024 + 1)[..], 0).unwrap();
  let dir = capture("/images/edits", input, oversized);
  open_day_db(&dir.path().join(format!("{DAY}.db")))
    .unwrap()
    .execute(
      r#"UPDATE request_downstream SET inbound_resp_headers = '{"content-encoding":"zstd"}'"#,
      [],
    )
    .unwrap();
  let summary = summary(&dir);
  assert_eq!(summary.messages.len(), 1);
  assert_eq!(summary.messages[0].kind, "image_input");
  assert!(summary.warning.unwrap().contains("exceeds"));
}

#[test]
fn multipart_edit_preserves_image_order_and_mask_without_exposing_upload_names() {
  let body = concat!(
    "--example\r\nContent-Disposition: form-data; name=\"prompt\"\r\n\r\nChange the sky\r\n",
    "--example\r\nContent-Disposition: form-data; name=\"image[]\"; filename=\"private.png\"\r\nContent-Type: image/png\r\n\r\nabc\r\n",
    "--example\r\nContent-Disposition: form-data; name=\"image[]\"; filename=\"second.png\"\r\n\r\ndef\r\n",
    "--example\r\nContent-Disposition: form-data; name=\"mask\"; filename=\"mask.png\"\r\n\r\nmask\r\n",
    "--example\r\nContent-Disposition: form-data; name=\"n\"\r\n\r\n1\r\n",
    "--example\r\nContent-Disposition: form-data; name=\"secret\"\r\n\r\nprivate\r\n--example--\r\n"
  );
  let dir = capture(
    "/v1/images/edits",
    body.as_bytes(),
    r#"{"data":[{"b64_json":"result"}]}"#,
  );
  open_day_db(&dir.path().join(format!("{DAY}.db")))
    .unwrap()
    .execute(
      r#"UPDATE request_downstream SET inbound_req_headers = '{"Content-Type":"multipart/form-data; boundary=example"}'"#,
      [],
    )
    .unwrap();
  let summary = summary(&dir);
  assert!(summary.warning.is_none());
  let json = serde_json::to_string(&summary).unwrap();
  assert!(!json.contains("private") && !json.contains("YWJj"));
  let request = summary.image_request.unwrap();
  assert_eq!(request.prompt.as_deref(), Some("Change the sky"));
  assert_eq!(request.n, Some(1));
  assert_eq!(summary.messages.len(), 4);
  assert_eq!(summary.messages[2].kind, "image_mask");
  for (index, expected) in ["YWJj", "ZGVm", "bWFzaw==", "result"].iter().enumerate() {
    assert_eq!(item(&dir, index), json!({"b64_json":expected}));
  }
}
