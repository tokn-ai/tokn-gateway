import assert from "node:assert/strict";
import type {
  LiveSnapshot,
  RecordedRequest,
  RequestProgress,
} from "../../lib/types";
import { formatBytes } from "../../lib/format";
import { filterRequests, requestFeed } from "./requests";

const base: RequestProgress = {
  request_id: "request:1",
  started_at_ms: 1240,
  active: true,
  elapsed_ms: 2000,
  model: "test-model",
  account_id: "account",
  provider_id: "provider",
  endpoint: "messages",
  status: null,
  failed: false,
  sent_bytes: 203,
  received_bytes: 3072,
  input_tokens: 100,
  output_tokens: 12,
  cached_tokens: 90,
  total_tokens: null,
};

const { active, ...fields } = base;
const stored: RecordedRequest = {
  ...fields,
  day: "2026-01-01",
  row_id: "9007199254740993",
  received_bytes: null,
  elapsed_ms: null,
};

const snapshot: LiveSnapshot = {
  workers: 2,
  reporting: 1,
  in_flight: 3,
  requests: [base],
};
const error = {
  ...stored,
  row_id: "43",
  request_id: "retry",
  started_at_ms: 2900,
  elapsed_ms: 900,
  status: 429,
  failed: true,
};
const older = {
  ...stored,
  row_id: "21",
  started_at_ms: 1000,
  elapsed_ms: 530,
  total_tokens: 125,
};
const feed = requestFeed(snapshot, [error, stored, older]);
assert.equal(feed.rows.length, 3);
assert.equal(feed.rows[0].recorded?.row_id, stored.row_id);
assert.equal(feed.rows[0].speed, 1536);
assert.equal(formatBytes(feed.speed!), "1.5 KiB");
assert.equal(feed.in_flight, 3);
assert.equal(feed.active, 1);
assert.equal(feed.median, 715);
assert.equal(feed.tokens, 349);
assert.equal(feed.errors, 1);
assert.deepEqual(filterRequests(feed.rows, "errors", "429"), [feed.rows[1]]);
assert.deepEqual(filterRequests(feed.rows, "active", " TEST-model "), [
  feed.rows[0],
]);
assert.equal(filterRequests(feed.rows, "all", "request:1").length, 2);
assert.equal(filterRequests(feed.rows, "errors", "request:1").length, 0);

const completed = requestFeed(
  {
    ...snapshot,
    in_flight: 0,
    requests: [{ ...base, active: false, elapsed_ms: 50 }],
  },
  [stored],
);
assert.equal(completed.rows.length, 1);
assert.equal(completed.rows[0].speed, null);
assert.equal(completed.speed, null);
assert.equal(completed.median, 50);

const history = requestFeed(null, [
  { ...stored, input_tokens: null, total_tokens: null },
]);
assert.equal(history.active, 0);
assert.equal(history.in_flight, null);
assert.equal(history.median, null);
assert.equal(history.rows[0].speed, null);
assert.equal(history.tokens, null);

const many = Array.from({ length: 55 }, (_, index) => ({
  ...stored,
  request_id: "test-" + index,
  started_at_ms: 2000 + index,
}));
const bounded = requestFeed(snapshot, many);
assert.equal(bounded.rows.length, 51);
assert.equal(bounded.rows[0].recorded, undefined);
assert.equal(bounded.rows[1].request_id, "test-54");
