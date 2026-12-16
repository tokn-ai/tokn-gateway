import assert from "node:assert/strict";
import type {
  LiveSnapshot,
  RecordedRequest,
  RequestProgress,
} from "../../lib/types";
import { formatBytes } from "../../lib/format";
import { requestFeed, requestView } from "./requests";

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
const now = 10_000;
const feed = requestFeed(snapshot, [error, stored, older], now);
assert.equal(feed.rows.length, 3);
assert.equal(feed.rows[0].recorded?.row_id, stored.row_id);
assert.equal(feed.rows[0].speed, 1536);
assert.equal(formatBytes(feed.speed!), "1.5 KiB");
assert.equal(feed.in_flight, 3);
assert.equal(feed.active, 1);
assert.equal(feed.median, 715);
assert.equal(feed.tokens, 349);
assert.equal(feed.errors, 1);
assert.deepEqual(requestView(feed, "errors", "429").rows, [feed.rows[1]]);
assert.deepEqual(requestView(feed, "active", " TEST-model ").rows, [
  feed.rows[0],
]);
assert.equal(requestView(feed, "all", "request:1").rows.length, 2);
assert.equal(requestView(feed, "errors", "request:1").rows.length, 0);

// Filter counts always describe the rows the button can actually show,
// even when other workers only supply a total or the search narrows the list.
for (const query of ["", "request:1", "429", "missing"]) {
  const { filters } = requestView(feed, "all", query);
  assert.equal(filters.length, 3);
  for (const { id, count } of filters) {
    assert.equal(requestView(feed, id, query).rows.length, count);
  }
}
const live_only = requestView(feed, "active", "");
assert.equal(live_only.selected, "active");
assert.equal(live_only.rows.length, 1);
assert.equal(live_only.filters.find((f) => f.id === "active")?.count, 1);
assert.deepEqual(requestView(feed, "all", "streaming").rows, live_only.rows);

// A worker can disappear while In flight is selected. Keep saved attempts
// accessible, including streams with a status but no completion time.
const recording = { ...stored, status: 200 };
for (const live of [
  null,
  { ...snapshot, reporting: 0, requests: [] },
  { ...snapshot, requests: [] },
  { ...snapshot, reporting: 2, requests: [] },
]) {
  const partial = requestFeed(live, [error, recording], now);
  assert.equal(partial.in_flight, live?.in_flight ?? null);
  assert.equal(partial.active, 0);
  const view = requestView(partial, "active", "");
  assert.equal(view.selected, "all");
  assert.deepEqual(
    view.filters.map((f) => f.id),
    ["all", "errors"],
  );
  assert.deepEqual(
    view.rows.map((r) => r.recorded),
    [error, recording],
  );
  assert.equal(requestView(partial, "errors", "").rows.length, 1);
  const recorded = requestView(partial, "all", "Recorded").rows;
  assert.equal(recorded.length, 1);
  assert.equal(recorded[0].tone, "pending");
  assert.deepEqual(requestView(partial, "all", "200").rows, recorded);
}

const idle = { ...snapshot, in_flight: 0, reporting: 2, requests: [] };
assert.equal(
  requestView(requestFeed(idle, [], now), "active", "").selected,
  "active",
);
const starting = requestFeed({ ...idle, requests: [base] }, [stored], now);
assert.equal(starting.in_flight, 0);
assert.equal(requestView(starting, "active", "").rows.length, 1);

const completed = requestFeed(
  {
    ...snapshot,
    in_flight: 0,
    requests: [{ ...base, active: false, elapsed_ms: 50 }],
  },
  [stored],
  now,
);
assert.equal(completed.rows.length, 1);
assert.equal(completed.rows[0].speed, null);
assert.equal(completed.speed, null);
assert.equal(completed.recent_speed, null);
assert.equal(completed.median, 50);

const recorded_rates = requestFeed(
  null,
  [
    { ...error, elapsed_ms: 1000, received_bytes: 500 },
    { ...older, elapsed_ms: 2000, received_bytes: 3000 },
    recording,
  ],
  now,
);
assert.equal(recorded_rates.speed, null);
assert.equal(recorded_rates.recent_speed, 1000);

const history = requestFeed(
  null,
  [{ ...stored, input_tokens: null, total_tokens: null }],
  now,
);
assert.equal(history.active, 0);
assert.equal(history.in_flight, null);
assert.equal(history.median, null);
assert.equal(history.rows[0].speed, null);
assert.equal(history.tokens, null);

const many = Array.from({ length: 750 }, (_, index) => ({
  ...stored,
  request_id: "test-" + index,
  started_at_ms: 2000 + index,
}));
const burst = requestFeed(snapshot, many, now);
assert.equal(burst.rows.length, 751);
assert.equal(burst.rows[0].recorded, undefined);
assert.equal(burst.rows[1].request_id, "test-749");
assert.equal(requestView(burst, "all", "test-0").rows.length, 1);

// Keep the inclusive start boundary across UTC midnight. Old workers can
// still return old completions, and old recordings can be cached on errors.
const end = Date.parse("2026-01-02T00:02:00Z");
const start = end - 300_000;
const boundary = { ...older, started_at_ms: start };
const ended = { ...base, active: false, started_at_ms: start };
const expired = { ...error, started_at_ms: start - 1 };
const future = { ...error, started_at_ms: end + 1 };
const windowed = requestFeed(
  {
    ...idle,
    requests: [ended, { ...ended, failed: true, started_at_ms: start - 1 }],
  },
  [boundary, expired, future, { ...stored, started_at_ms: end }],
  end,
);
assert.equal(windowed.rows.length, 2);
assert.equal(windowed.rows[1].recorded, boundary);
assert.equal(windowed.errors, 0);
assert.equal(windowed.tokens, 224);
assert.equal(windowed.median, ended.elapsed_ms);
assert.equal(
  requestFeed({ ...idle, requests: [ended] }, [boundary], end + 1).rows.length,
  0,
);
assert.equal(requestFeed(null, [expired], end).rows.length, 0);

// A stream stays pinned and inspectable even after its start ages out.
// A different attempt with the same timestamp must not appear beside it.
const long = requestFeed(
  snapshot,
  [stored, { ...stored, request_id: "unrelated" }],
  end,
);
assert.equal(long.rows.length, 1);
assert.equal(long.rows[0].recorded, stored);
assert.equal(long.median, null);
assert.equal(requestFeed(idle, [stored], end).rows.length, 0);
