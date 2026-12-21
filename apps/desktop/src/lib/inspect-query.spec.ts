import assert from "node:assert/strict";
import {
  appendRequestFilters,
  inspectQuery,
  requestFamilies,
  webActionsQuery,
} from "./inspect-query";
import { WEB_PATH } from "./llm-endpoint";
assert.deepEqual(
  inspectQuery(
    "/api/request?day=2026-09-25&request_id=req%2Fone&row_id=9223372036854775807",
  ),
  {
    kind: "request",
    day: "2026-09-25",
    request_id: "req/one",
    row_id: "9223372036854775807",
  },
);
assert.deepEqual(
  inspectQuery("/api/session-node?session_id=a%2Fb&node_id=x%2By"),
  { kind: "session_node", session_id: "a/b", node_id: "x+y" },
);
const filters = {
  query: "model + draft",
  provider_id: "one",
  url_path: "/images/edits",
  status: "429",
  errors_only: true,
  has_image_input: true,
  operation: "images" as const,
};
const params = new URLSearchParams({ day: "2026-01-02", limit: "100" });
appendRequestFilters(params, filters);
params.set("cursor", "next+page");
assert.deepEqual(inspectQuery(`/api/requests?${params}`), {
  kind: "requests",
  day: "2026-01-02",
  limit: 100,
  session_id: undefined,
  cursor: "next+page",
  ...filters,
  operation: undefined,
  images_only: true,
  status: 429,
});
const unfiltered = new URLSearchParams();
appendRequestFilters(unfiltered, {
  query: "",
  provider_id: "",
  url_path: "",
  status: "",
  errors_only: false,
  has_image_input: false,
});
const legacy_images = inspectQuery("/api/requests?images_only=true");
assert.equal(legacy_images.kind, "requests");
assert.equal(legacy_images.images_only, true);
assert.equal(unfiltered.toString(), "");
const default_query = inspectQuery("/api/requests");
assert.equal(default_query.kind, "requests");
assert.equal(default_query.images_only, false);
assert.equal(default_query.has_image_input, false);
assert.equal(default_query.errors_only, false);
for (const operation of ["text", "approval", "web", "transcription"] as const) {
  const params = new URLSearchParams({ day: "2026-01-02" });
  appendRequestFilters(params, {
    operation,
    errors_only: true,
    has_image_input: true,
  });
  params.set("cursor", "page+two");
  const page = inspectQuery(`/api/requests?${params}`);
  assert.equal(page.kind, "requests");
  assert.equal(page.operation, operation);
  assert.equal(page.day, "2026-01-02");
  assert.equal(page.images_only, false);
  assert.equal(page.errors_only, true);
  assert.equal(page.has_image_input, true);
  assert.equal(page.cursor, "page+two");
}
assert.throws(() => inspectQuery("/api/requests?operation=other"));
assert.deepEqual(
  requestFamilies.map(({ label }) => label),
  ["Text", "Image", "Web", "Audio", "Approval"],
);
for (const endpoint of [
  "messages",
  "web_query",
  "web_fetch",
  "chat_completions",
  "responses",
]) {
  assert.throws(() => inspectQuery(`/api/requests?operation=${endpoint}`));
}
const message = {
  day: "2026-01-02",
  request_id: "message",
  endpoint: "messages",
  inbound_req_url: "/v1/messages",
};
const web = { ...message, request_id: "search", endpoint: "web" };
assert.equal(webActionsQuery([]), undefined);
assert.equal(webActionsQuery([message]), undefined);
assert.deepEqual(
  webActionsQuery([
    message,
    web,
    { ...web },
    { ...message, request_id: "fetch:2", inbound_req_url: WEB_PATH },
    {
      ...message,
      request_id: "other",
      inbound_req_url: `/status?target=${WEB_PATH}`,
    },
    { ...web, day: "2026-01-01", request_id: "old" },
  ]),
  { kind: "web_actions", day: message.day, request_ids: ["search", "fetch:2"] },
);
for (const [route, kind] of [
  ["request-transcription", "request_transcription"],
  ["request-transcription-audio", "request_transcription_audio"],
]) {
  assert.deepEqual(
    inspectQuery(
      `/api/${route}?day=2026-01-02&request_id=a%2Fb&row_id=9223372036854775807`,
    ),
    {
      kind,
      day: "2026-01-02",
      request_id: "a/b",
      row_id: "9223372036854775807",
    },
  );
  assert.throws(() => inspectQuery(`/api/${route}?request_id=a`));
  assert.throws(() => inspectQuery(`/api/${route}?day=2026-01-02`));
}
for (const locator of [
  "https://example.com/api/info",
  "//example.com/api/info",
  "/api/unknown",
  "/api/request",
  "/api/sessions?limit=NaN",
  "/api/sessions?limit=9007199254740993",
])
  assert.throws(() => inspectQuery(locator));
console.log("Inspector query transport tests passed");
