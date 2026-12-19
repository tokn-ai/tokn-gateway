import assert from "node:assert/strict";
import { appendRequestFilters, inspectQuery } from "./inspect-query";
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
  images_only: true,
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
  status: 429,
});
const unfiltered = new URLSearchParams();
appendRequestFilters(unfiltered, {
  query: "",
  provider_id: "",
  url_path: "",
  status: "",
  errors_only: false,
  images_only: false,
});
assert.equal(unfiltered.toString(), "");
const default_query = inspectQuery("/api/requests");
assert.equal(default_query.kind, "requests");
assert.equal(default_query.images_only, false);
assert.equal(default_query.errors_only, false);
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
