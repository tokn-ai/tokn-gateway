import assert from "node:assert/strict";
import { matchPolicy, recordedPolicy } from "./investigation";
import type {
  RequestDetail,
  RequestSummary,
  RoutingOverview,
  RoutingProfileSummary,
} from "./types";

const source = { path: "config.toml", section: "defaults", generated: true };
const primary: RoutingProfileSummary = {
  id: "default",
  route_id: "main",
  route_kind: "managed",
  api_path: "/v1",
  fields: [],
  source,
};
const coding = {
  ...primary,
  id: "coding",
  route_id: "code",
  api_path: "/work%2Fcode/v1",
  source: { ...source, section: "profiles.coding", generated: false },
};
const overview: RoutingOverview = {
  profiles: [primary, coding],
  routes: [primary, coding].map((profile) => ({
    id: profile.route_id!,
    kind: profile.route_kind,
    fields: [],
    target: "Automatic provider",
    source,
    used_by: [profile.id],
  })),
  model_scores: [],
};
const request: RequestSummary = {
  day: "2026-01-16",
  row_id: "42",
  request_id: "example",
  ts: 0,
  endpoint: "responses",
  request_classification: null,
  status: 429,
  request_error: null,
  session_id: null,
  account_id: "coding",
  provider_id: "main",
  model: "code",
  inbound_req_method: "POST",
  inbound_req_url: null,
  inbound_resp_status: 429,
  outbound_resp_status: 429,
};

function detail(ctx_json: unknown): RequestDetail {
  return {
    day: request.day,
    row_id: request.row_id,
    request: { ctx_json },
  };
}

function match(
  inbound_req_url: string | null,
  selected?: RequestDetail,
  saved = overview,
) {
  return matchPolicy({ ...request, inbound_req_url }, selected, saved);
}

for (const operation of [
  "responses",
  "chat/completions",
  "messages",
  "models",
  "providers",
]) {
  const result = match(`/v1/${operation}?model=code#sample`);
  assert.equal(result.profile, primary);
  assert.equal(result.route, overview.routes[0]);
}
assert.equal(match("/work%2fcode/v1/messages").profile, coding);
for (const url of [
  null,
  "https://upstream.invalid/v1/responses",
  "//upstream.invalid/v1/responses",
  "/v1",
  "/v10/responses",
  "/v1/unknown",
  "/v1/responses/more",
  "/work/code/v1/messages",
  "/unrelated/../v1/responses",
  "/unrelated/%2e%2e/v1/responses",
  "/another?next=/v1/responses",
]) {
  const result = match(url);
  assert.equal(result.profile, undefined);
  assert.equal(result.route, undefined);
}
assert.equal(
  match("/v1/messages", detail({ pipeline_id: "proxy" })).profile,
  undefined,
);

assert.equal(
  recordedPolicy(detail(JSON.stringify({ profile_id: "coding" }))).profile_id,
  "coding",
);
const recorded = detail({ profile_id: "coding", route_id: "code" });
assert.equal(match("/v1/messages", recorded).profile, coding);
assert.equal(match(null, detail({ route: "main" })).route, overview.routes[0]);
assert.equal(
  match("/v1/messages", detail({ route_id: "code" })).profile,
  undefined,
);
assert.equal(
  match("/v1/messages", detail({ profile_id: "removed" })).profile,
  undefined,
);
assert.match(
  match(null, detail({ profile_id: "coding", route_id: "main" })).basis,
  /different route/,
);
assert.equal(
  match("/v1/messages", { ...recorded, row_id: "43" }).profile,
  primary,
);
assert.equal(
  match("/v1/messages", { ...recorded, day: "2026-01-15" }).profile,
  primary,
);
assert.equal(recordedPolicy(detail({ profile_id: 7 })).profile_id, undefined);
assert.equal(recordedPolicy(detail("not an object")).route_id, undefined);

const defaults = primary;
const named = {
  ...defaults,
  api_path: "/default/v1",
  source: { ...source, section: "profiles.default", generated: false },
};
const duplicateProfiles = {
  profiles: [defaults, named],
  routes: [],
  model_scores: [],
};
const ambiguous = detail({ profile_id: "default" });
assert.equal(match(null, ambiguous, duplicateProfiles).profile, undefined);
assert.equal(
  match("/v1/messages", ambiguous, duplicateProfiles).profile,
  defaults,
);
assert.equal(
  match("/default/v1/messages", ambiguous, duplicateProfiles).profile,
  named,
);
assert.equal(
  match("/default/v1/messages", ambiguous, duplicateProfiles).route,
  undefined,
);
assert.equal(
  match("/v1/messages", undefined, {
    ...duplicateProfiles,
    profiles: [defaults, defaults],
  }).profile,
  undefined,
);

console.log("Saved policy matching tests passed");
