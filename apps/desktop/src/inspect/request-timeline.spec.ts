import { strict as assert } from "node:assert";
import { formatMilliseconds, requestKey, requestOutcome } from "./format";
import {
  investigationTarget,
  loadedRequestSummary,
  requestTimeline,
} from "./request-timeline";
import type { RequestSummary } from "./types";

function row(ts: number, fields: Partial<RequestSummary> = {}): RequestSummary {
  return {
    day: "2026-01-16",
    row_id: String(ts),
    request_id: "request",
    ts,
    endpoint: null,
    request_classification: null,
    status: 200,
    request_error: null,
    session_id: null,
    account_id: null,
    provider_id: null,
    model: null,
    inbound_req_method: null,
    inbound_req_url: null,
    inbound_resp_status: null,
    outbound_resp_status: null,
    ...fields,
  };
}

assert.equal(requestTimeline([], undefined), undefined);
assert.equal(requestTimeline([row(0)], undefined), undefined);
assert.equal(requestTimeline([row(1), row(1)], undefined), undefined);

const latest = row(60_000);
const failure = row(59_000, {
  inbound_resp_status: 200,
  outbound_resp_status: 429,
});
const earlier = row(58_990, { request_error: "timed out" });
const earliest = row(0);
assert.equal(investigationTarget([]), undefined);
assert.equal(investigationTarget([latest, earliest]), latest);
assert.equal(investigationTarget([latest, failure, earlier]), failure);
const timeline = requestTimeline(
  [latest, failure, earlier, earliest],
  requestKey(earliest),
);
assert.ok(timeline);
assert.equal(timeline.errors, 2);
assert.equal(timeline.peak, 3);
assert.equal(timeline.buckets[0].target, earliest);
assert.equal(timeline.buckets[0].selected, true);
assert.equal(timeline.buckets.at(-1)?.selected, false);
assert.equal(timeline.buckets.at(-1)?.target, failure);
assert.equal(timeline.buckets[1].target, undefined);
assert.equal(
  timeline.buckets.reduce((n, b) => n + b.count, 0),
  4,
);

assert.equal(requestOutcome(failure).label, "429");
assert.equal(requestOutcome(earlier).label, "ERR");
assert.equal(
  requestOutcome(row(0, { status: 504, inbound_resp_status: 200 })).tone,
  "error",
);
assert.equal(requestOutcome(row(0, { status: null })).tone, "neutral");
assert.equal(requestOutcome(row(0, { status: 302 })).tone, "warning");
assert.equal(requestOutcome(latest).tone, "success");
assert.equal(formatMilliseconds(-1), "—");
assert.equal(formatMilliseconds(0), "0 ms");
assert.equal(formatMilliseconds(1234), "1.23 s");

assert.deepEqual(loadedRequestSummary([]), {
  latest_error: undefined,
  models: [],
});
assert.equal(loadedRequestSummary([latest]).latest_error, undefined);
const transcription = row(70_000, {
  endpoint: "/backend-api/transcribe",
  model: "unknown",
});
assert.deepEqual(loadedRequestSummary([transcription, latest]).models, [
  { latest: transcription, count: 2 },
]);
const first_model = row(6000, { model: "first" });
const next_model = row(5000, { model: "next", outbound_resp_status: 502 });
const summary = loadedRequestSummary([
  first_model,
  next_model,
  row(3000, { model: "next", status: 429 }),
  row(2000, { model: "next" }),
  row(1000),
]);
assert.equal(summary.latest_error, next_model);
assert.equal(summary.models[0].latest, next_model);
assert.deepEqual(
  summary.models.map(({ count, latest }) => [latest.model, count]),
  [
    ["next", 3],
    ["first", 1],
    [null, 1],
  ],
);
console.log("Request timeline and summary tests passed");
