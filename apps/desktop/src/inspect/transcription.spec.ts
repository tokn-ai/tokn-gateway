import { strict as assert } from "node:assert";
import { requestKind, tokenSummary } from "./llm-request";
import { savedAudio, savedTranscript } from "./transcription";

const path = "/backend-api/transcribe";
const request = { endpoint: path, model: "unknown", usage_json: null };
assert.equal(requestKind(request), "transcription");
assert.equal(requestKind({ endpoint: "transcription" }), "transcription");
assert.equal(
  requestKind({ inbound_req_url: `https://example.invalid${path}?source=x` }),
  "transcription",
);
assert.deepEqual(tokenSummary(request), []);
for (const endpoint of [
  "/v1/audio/transcriptions",
  "/backend-api/codex/realtime/calls",
  `${path}/`,
  `${path}-more`,
  `/prefix${path}`,
  `/other?to=${path}`,
]) {
  assert.equal(requestKind({ ...request, endpoint }), "http");
}
assert.equal(requestKind({ outbound_req_url: path }), "http");
assert.equal(requestKind({ usage_json: { kind: "transcription" } }), "http");
for (const text of ["", "  \n\t"]) {
  assert.deepEqual(savedTranscript({ text }), { status: "empty" });
}
assert.deepEqual(savedTranscript({ text: null }), { status: "unavailable" });
const text = "  First line.\n第二行。";
assert.deepEqual(savedTranscript({ text }), { status: "ready", text });

assert.equal(savedAudio({ mime_type: null, data_base64: null }), undefined);
for (const [mime_type, bytes] of [
  ["audio/wav", "RIFF\x08\0\0\0WAVEfmt "],
  ["audio/mpeg", "ID3\x03\x00\x00"],
  ["audio/mpeg", "\xff\xfb\x90\x64"],
] as const) {
  const blob = savedAudio({ mime_type, data_base64: btoa(bytes) });
  assert.equal(blob?.type, mime_type);
  assert.deepEqual(
    new Uint8Array(await blob!.arrayBuffer()),
    Uint8Array.from(bytes, (c) => c.charCodeAt(0)),
  );
}
for (const data_base64 of [
  "https://example.invalid/remote.wav",
  "data:audio/wav;base64,AAAA",
  btoa("ID3"),
  btoa("RIFF\x08\0\0\0WEBP"),
  btoa("<svg/>"),
  "A".repeat(14 * 1024 * 1024),
]) {
  assert.throws(() => savedAudio({ mime_type: "audio/wav", data_base64 }));
}
console.log("Transcription display and saved audio tests passed");
