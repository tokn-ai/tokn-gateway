import { strict as assert } from "node:assert";
import { imageSource, messageImages } from "./image-source";

const png =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const src = `data:image/png;base64,${png}`;
const responses = { type: "input_image", image_url: src };
const chat = { type: "image_url", image_url: { url: src } };
const messages = {
  type: "image",
  source: { type: "base64", media_type: "image/png", data: png },
};
const generated = { type: "image_generation_call", result: png };
const screenshot = { type: "computer_screenshot", image_url: src };
for (const image of [
  png,
  src,
  responses,
  chat,
  messages,
  generated,
  screenshot,
  { url: src },
  { b64_json: png },
  { image_url: src },
  { type: "output_image", data: png },
  { image_base64: png },
]) {
  assert.deepEqual(imageSource(image), { src });
}

for (const [format, signature] of [
  ["jpeg", "\xff\xd8\xff\xe0"],
  ["gif", "GIF87a"],
  ["gif", "GIF89a"],
  ["webp", "RIFF\x00\x00\x00\x00WEBP"],
]) {
  const data = btoa(signature);
  assert.deepEqual(imageSource(data), {
    src: `data:image/${format};base64,${data}`,
  });
}

function rejected(value: unknown, reason: RegExp) {
  const result = imageSource(value);
  assert.ok("reason" in result);
  assert.match(result.reason, reason);
  assert.ok(!result.reason.includes("private"));
}

const url = "https://example.invalid/private";
for (const remote of [
  url,
  { url },
  { image_url: { url } },
  { image_url: "//example.invalid/private" },
  { type: "image", source: { type: "url", url } },
]) {
  rejected(remote, /remote/i);
}
rejected({ type: "input_image", file_id: "private" }, /file reference/i);
rejected({ source: { type: "file", file_id: "private" } }, /file reference/i);
rejected(png + "A".repeat(14 * 1024 * 1024), /limit/);
for (const empty of [null, "", {}, { ...generated, result: null }]) {
  rejected(empty, /no image/i);
}
for (const value of [
  "file:///private",
  "javascript:alert(1)",
  `data:image/svg+xml;base64,${png}`,
  `data:image/png;base64,${btoa("<svg/>")}`,
  `data:image/jpeg;base64,${png}`,
  `data:text/html;base64,${png}`,
  btoa("RIFF\x00\x00\x00\x00WAVE"),
  png + "AAA",
  png.slice(0, -3),
  png.slice(0, -2) + "==x",
  png.slice(0, -2) + "\n=",
  png.slice(0, -2) + "?=",
]) {
  rejected(value, /invalid/i);
}

const text = { type: "text", text: "Draw a tree" };
assert.deepEqual(messageImages(generated), [generated]);
assert.deepEqual(
  messageImages({ type: "computer_call_output", output: screenshot }),
  [screenshot],
);
assert.deepEqual(messageImages({ content: [text, chat, responses] }), [
  chat,
  responses,
]);
assert.deepEqual(
  messageImages({ type: "function_call_output", output: [text, responses] }),
  [responses],
);
assert.deepEqual(
  messageImages({
    content: [text, { type: "tool_result", content: [messages] }, chat],
  }),
  [messages, chat],
);
assert.deepEqual(messageImages([text, chat]), [chat]);
assert.deepEqual(
  messageImages({
    content: [text, { type: "custom", content: [chat] }, JSON.stringify(chat)],
    arguments: { content: [messages] },
  }),
  [],
);
