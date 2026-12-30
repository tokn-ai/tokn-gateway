import assert from "node:assert/strict";
import type {
  LiveSnapshot,
  RecordedRequest,
  RequestProgress,
} from "../../lib/types";
import { formatBytes } from "../../lib/format";
import { delayedWriteAge } from "../../lib/persistence";
import {
  imageOperation,
  isLlmEndpoint,
  isTranscription,
} from "../../lib/llm-endpoint";
import {
  liveImageLabels,
  liveModelLabels,
  modelIndicators,
  requestFeed,
  requestView,
} from "./requests";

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
  oldest_pending_write_ms: null,
  requests: [base],
};
for (const age of [undefined, null, 0, 4_999]) {
  assert.equal(delayedWriteAge(age), undefined);
}
assert.equal(delayedWriteAge(5_000), "5s");
assert.equal(delayedWriteAge(1_210_000), "20m 10s");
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
const feed = requestFeed(snapshot, [error, stored, older], now, false);
assert.deepEqual(modelIndicators(feed.rows[0]), {
  compaction: false,
  fast: false,
});
for (const compaction of [false, true]) {
  for (const priority of [false, true]) {
    const flags = { compaction, priority };
    const expected = { compaction, fast: priority };
    const live = { ...snapshot, requests: [{ ...base, ...flags }] };
    const saved = { ...stored, ...flags };
    assert.deepEqual(
      modelIndicators(requestFeed(live, [], now).rows[0]),
      expected,
    );
    assert.deepEqual(
      modelIndicators(requestFeed(null, [saved], now).rows[0]),
      expected,
    );
    assert.deepEqual(
      modelIndicators(requestFeed(snapshot, [saved], now).rows[0]),
      expected,
    );
  }
}
const compact = { ...stored, endpoint: "responses_compact" };
assert.deepEqual(modelIndicators(requestFeed(null, [compact], now).rows[0]), {
  compaction: true,
  fast: false,
});
const other_attempt = { ...older, priority: true, compaction: true };
assert.deepEqual(
  modelIndicators(requestFeed(snapshot, [other_attempt], now).rows[0]),
  {
    compaction: false,
    fast: false,
  },
);
assert.equal(feed.rows.length, 3);
assert.equal(feed.rows[0].recorded?.row_id, stored.row_id);
assert.equal(feed.rows[0].speed, 1536);
assert.equal(formatBytes(feed.speed!), "1.5 KiB");
assert.equal(feed.in_flight, 3);
assert.equal(feed.active, 1);
assert.equal(feed.median, 715);
assert.equal(feed.tokens, 349);
const vision = requestFeed(
  snapshot,
  [{ ...stored, active_image_input: true, image_input: { user: 1, tool: 2 } }],
  now,
);
assert.equal(liveModelLabels(vision.rows[0]).subtitle, "messages");
assert.deepEqual(liveImageLabels(vision.rows[0]), {
  input: "1 image from user · 2 images from tool results",
});
assert.deepEqual(
  liveImageLabels({
    ...vision.rows[0],
    active_image_input: false,
    input_image_tokens: 5,
  }),
  {},
);
assert.equal(requestView(vision, "all", "tool results").rows.length, 1);
assert.equal(requestView(vision, "all", "image input").rows.length, 1);
assert.deepEqual(
  liveImageLabels({ ...vision.rows[0], image_input: undefined }),
  { input: "Image input" },
);
assert.deepEqual(
  liveImageLabels({
    ...vision.rows[0],
    compaction: true,
    output_image_tokens: 3,
  }),
  {},
);
const late_usage = requestFeed(
  {
    ...snapshot,
    requests: [
      {
        ...base,
        active: false,
        input_tokens: null,
        output_tokens: null,
        endpoint: "responses",
      },
    ],
  },
  [{ ...stored, endpoint: "images_generations", total_tokens: 130 }],
  now,
);
assert.deepEqual(liveImageLabels(late_usage.rows[0]), {
  generation: "Image generation",
});
assert.equal(late_usage.tokens, 130);
assert.equal(late_usage.token_reports, 1);
assert.deepEqual(
  liveImageLabels({ ...vision.rows[0], output_image_tokens: 18 }),
  {
    input: "1 image from user · 2 images from tool results",
    generation: "Image generation",
  },
);
assert.equal(
  liveImageLabels({ ...vision.rows[0], output_image_tokens: 0 }).generation,
  undefined,
);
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
  const partial = requestFeed(live, [error, recording], now, false);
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
const starting = requestFeed(
  { ...idle, requests: [base] },
  [stored],
  now,
  false,
);
assert.equal(starting.in_flight, 0);
assert.equal(requestView(starting, "active", "").rows.length, 1);

// Progress delivery is best effort. A completed attempt can still look
// active in the worker snapshot, even while another request is streaming.
const missed = { ...idle, requests: [base] };
const finished = { ...stored, elapsed_ms: 0, status: 200 };
const reconciled = requestFeed(missed, [finished], now);
assert.equal(reconciled.in_flight, 0);
assert.equal(reconciled.tracked, 0);
assert.equal(reconciled.rows.length, 1);
assert.equal(reconciled.rows[0].recorded, finished);
assert.equal(reconciled.rows[0].tone, "complete");
assert.equal(reconciled.rows[0].elapsed_ms, 0);
assert.equal(reconciled.speed, null);
const mixed = requestFeed(
  { ...idle, in_flight: 1, requests: [base, { ...base, request_id: "other" }] },
  [{ ...finished, status: 502, failed: true }],
  now,
);
assert.equal(mixed.tracked, 1);
assert.equal(mixed.in_flight, 1);
assert.equal(mixed.rows[0].request_id, "other");
assert.equal(mixed.errors, 1);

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
assert.equal(requestFeed(missed, [finished], end).rows.length, 0);

// Scope the statistics as well as the list. A provider, model, HTTP failure
// or token count alone is insufficient to identify an LLM operation.
const other = {
  ...base,
  endpoint: null,
  request_id: "http",
  received_bytes: 5_000_000,
  total_tokens: 50_000,
};
const other_error = {
  ...error,
  request_id: "http-error",
  endpoint: "models",
  elapsed_ms: 30_000,
};
const traffic = { ...idle, requests: [base, other], in_flight: 2 };
const saved = [stored, error, other_error];
const models = requestFeed(traffic, saved, now);
assert.equal(models.tracked, 2);
assert.equal(models.in_flight, 1);
assert.equal(models.active, 1);
assert.equal(models.speed, 1536);
assert.equal(models.max_speed, 1536);
assert.equal(models.tokens, 224);
assert.equal(models.token_reports, 2);
assert.equal(models.errors, 1);
assert.equal(models.median, 900);
assert.deepEqual(
  requestView(models, "all", "").filters.map((f) => f.count),
  [2, 1, 1],
);
assert.equal(requestView(models, "errors", "http").rows.length, 0);
const everything = requestFeed(traffic, saved, now, false);
assert.equal(everything.in_flight, 2);
assert.equal(everything.rows.length, 4);
assert.equal(everything.errors, 2);
assert.equal(everything.tokens, 50336);

// Old workers can return an unknown operation until the saved attempt
// identifies it. A different attempt with that ID must not change its type.
const unidentified = { ...base, endpoint: null };
const unknown = { ...idle, in_flight: 1, requests: [unidentified] };
const no_llm = requestFeed(unknown, [other_error], now, true);
assert.equal(no_llm.active, 0);
assert.equal(no_llm.in_flight, 0);
assert.equal(no_llm.rows.length, 0);
assert.equal(no_llm.can_filter_active, true);
assert.equal(requestFeed(unknown, [older], now, true).active, 0);
for (const endpoint of [
  "responses",
  "messages",
  "chat_completions",
  "chat",
  "responses_compact",
  "images_edits",
  "images_generations",
  "images_variations",
  "transcription",
  "web",
]) {
  const matched = { ...stored, endpoint };
  const scoped = requestFeed(unknown, [matched], now, true);
  assert.equal(scoped.rows.length, 1);
  assert.equal(scoped.rows[0].recorded, matched);
  assert.equal(scoped.rows[0].endpoint, endpoint);
  assert.equal(scoped.in_flight, 1);
}

const approval = { ...base, model: "codex-auto-review", endpoint: "responses" };
const with_image = requestFeed(
  {
    ...snapshot,
    requests: [
      {
        ...approval,
        active_image_input: true,
        image_input: { user: 0, tool: 1 },
      },
    ],
  },
  [],
  now,
).rows[0];
assert.equal(liveModelLabels(with_image).title, "Approval");
assert.deepEqual(liveImageLabels(with_image), {
  input: "1 image from tool results",
});
const web = {
  ...base,
  request_id: "search",
  endpoint: "web",
  model: null,
  input_tokens: null,
  output_tokens: null,
};
const operations = requestFeed(
  { ...idle, requests: [approval, web], in_flight: 2 },
  [other_error],
  now,
);
assert.equal(operations.in_flight, 2);
assert.equal(operations.rows.length, 2);
assert.equal(operations.token_reports, 1);
assert.equal(operations.tokens, 112);
assert.deepEqual(
  liveModelLabels(requestView(operations, "active", "approval").rows[0]),
  {
    title: "Approval",
    subtitle: "codex-auto-review",
    icon: "approval",
  },
);
for (const term of [
  "web",
  "query",
  "fetch",
  "/backend-api/codex/alpha/search",
]) {
  const { rows } = requestView(operations, "all", term);
  assert.equal(rows.length, 1);
  assert.deepEqual(liveModelLabels(rows[0]), {
    title: "Web",
    subtitle: "Query & fetch",
    icon: "web",
  });
}
const saved_web = { ...stored, endpoint: "web" };
const joined = requestFeed(unknown, [saved_web], now);
assert.deepEqual(liveModelLabels(joined.rows[0]), {
  title: "Web",
  subtitle: "test-model",
  icon: "web",
});
assert.equal(joined.rows.length, 1);
const saved_review = {
  ...stored,
  endpoint: "responses",
  model: approval.model,
};
const saved_approvals = requestFeed(
  null,
  [
    saved_review,
    { ...saved_review, model: "codex-auto-review-preview" },
    { ...saved_review, endpoint: "messages" },
    { ...saved_review, endpoint: "responses_compact" },
  ],
  now,
);
assert.equal(requestView(saved_approvals, "all", "approval").rows.length, 1);

// The worker and the local history reader emit the safe label. Only
// Investigate examines the full path, even if no model was recorded.
for (const target of [
  "/backend-api/transcribe",
  "/backend-api/transcribe?key=private",
  "https://example.test/backend-api/transcribe#private",
]) {
  assert.equal(isTranscription(target), true);
  assert.equal(isLlmEndpoint(target), false);
}
for (const target of [
  null,
  "/transcribe",
  "/transcription",
  "/backend-api/transcribe/",
  "/backend-api/transcribe/results",
  "/backend-api/Transcribe",
  "/other/backend-api/transcribe",
  "https://example.test/other/backend-api/transcribe",
  "/models?next=/backend-api/transcribe",
  "/v1/audio/transcriptions",
  "/backend-api/codex/realtime/calls",
]) {
  assert.equal(isTranscription(target), false);
  assert.equal(isLlmEndpoint(target), false);
}
const audio = {
  ...stored,
  model: "unknown",
  endpoint: "transcription",
  input_tokens: null,
  output_tokens: null,
  cached_tokens: null,
  status: 200,
  elapsed_ms: 1400,
};
assert.equal(isTranscription(audio.endpoint), true);
const transcribed = requestFeed(null, [audio, other_error], now);
assert.equal(transcribed.rows.length, 1);
assert.equal(transcribed.median, 1400);
assert.equal(transcribed.tokens, null);
assert.equal(transcribed.token_reports, 0);
assert.deepEqual(liveModelLabels(transcribed.rows[0]), {
  title: "Transcription",
  subtitle: "/backend-api/transcribe",
  icon: "mic",
});
for (const term of ["transcribe", "Transcription", "/backend-api/transcribe"]) {
  assert.equal(requestView(transcribed, "all", term).rows.length, 1);
}
const uploading = requestFeed(
  {
    ...idle,
    requests: [{ ...base, model: null, endpoint: audio.endpoint }],
    in_flight: 1,
  },
  [],
  now,
);
assert.equal(uploading.in_flight, 1);
assert.equal(liveModelLabels(uploading.rows[0]).title, "Transcription");
assert.deepEqual(
  liveModelLabels({ ...uploading.rows[0], model: "speech-model" }),
  {
    title: "speech-model",
    subtitle: "Transcription",
    icon: "mic",
  },
);

// Live gets safe labels only. The inspector can also derive a hint from a
// routed path, but a raw URL in a Live snapshot must never pass the filter.
for (const [path, endpoint, label] of [
  ["/v1/images/edits/?key=private", "images_edits", "Image edit"],
  [
    "https://example.test/private/IMAGES/GENERATIONS",
    "images_generations",
    "Image generation",
  ],
  ["/images/variations#fragment", "images_variations", "Image variation"],
] as const) {
  assert.equal(imageOperation(path), endpoint);
  assert.equal(imageOperation(endpoint.toUpperCase()), endpoint);
  assert.equal(isLlmEndpoint(path), false);
  const request = { ...base, model: "gpt-image-2", endpoint };
  const feed = requestFeed({ ...snapshot, requests: [request] }, [], now);
  assert.equal(feed.active, 1);
  assert.equal(liveModelLabels(feed.rows[0]).subtitle, label);
  const images = liveImageLabels(feed.rows[0]);
  assert.equal(images.generation, "Image generation");
  assert.equal(
    images.input,
    endpoint === "images_generations" ? undefined : "Image input",
  );
  assert.equal(requestView(feed, "active", label).rows.length, 1);
  const history = requestFeed(null, [{ ...error, endpoint }], now);
  assert.equal(history.errors, 1);
  assert.equal(requestView(history, "errors", label).rows.length, 1);
}
for (const other of [
  null,
  "/v1/models?next=/images/edits",
  "/v1/other-images/generations",
  "https://images/edits",
  "/images/edits/123",
  "image_generation",
]) {
  assert.equal(imageOperation(other), undefined);
  const request = { ...stored, model: "gpt-image-2", endpoint: other };
  assert.equal(requestFeed(null, [request], now).rows.length, 0);
}

const counts_only = requestFeed(
  { ...idle, reporting: 0, in_flight: 2 },
  [error, other_error],
  now,
  true,
);
assert.equal(counts_only.in_flight, null);
assert.equal(counts_only.rows.length, 1);
assert.equal(counts_only.can_filter_active, false);
assert.equal(requestFeed(null, [other_error], now, true).rows.length, 0);
