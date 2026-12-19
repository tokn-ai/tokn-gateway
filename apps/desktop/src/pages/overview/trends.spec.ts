import assert from "node:assert/strict";
import {
  activityPeriod,
  earlierDay,
  errorSample,
  imageActivity,
  transcriptionTotals,
} from "./trends";
import type { RequestSummary, StorageSummary } from "../../lib/types";

const today = "2024-03-02";
const speech = {
  with_text: 2,
  empty: 1,
  failed: 1,
  unavailable: 0,
  latency_ms: [400, 0, 20, 12],
};
assert.deepEqual(
  transcriptionTotals([
    speech,
    {
      with_text: 0,
      empty: 1,
      failed: 0,
      unavailable: 1,
      latency_ms: [33, 1500],
    },
  ]),
  {
    requests: 6,
    with_text: 2,
    empty: 2,
    unavailable: 1,
    failed: 1,
    median_ms: 26.5,
    p95_ms: 1500,
  },
);
assert.deepEqual(speech.latency_ms, [400, 0, 20, 12]);
assert.equal(transcriptionTotals([]).median_ms, undefined);
assert.equal(transcriptionTotals([]).p95_ms, undefined);
assert.equal(
  transcriptionTotals([
    { ...speech, latency_ms: Array.from({ length: 20 }, (_, i) => i + 1) },
  ]).p95_ms,
  19,
);
const rows = Array.from({ length: 31 }, (_, offset) => ({
  day: earlierDay(today, offset),
  requests: offset === 0 ? 8_000 : 3,
  input_tokens: 100,
  output_tokens: 40,
  cached_tokens: 50,
  total_tokens: 150,
}));
const storage: StorageSummary = {
  usage_bytes: 1_000,
  sessions_bytes: 50,
  request_bytes: 150,
  archive_bytes: 450,
  days: [
    { day: today, request_bytes: 100, archive_bytes: 0 },
    { day: earlierDay(today, 6), request_bytes: 50, archive_bytes: 100 },
    { day: earlierDay(today, 7), request_bytes: 0, archive_bytes: 50 },
    { day: earlierDay(today, 30), request_bytes: 0, archive_bytes: 300 },
  ],
};
const week = activityPeriod(rows, storage, today, 7);
assert.equal(week.days[0].day, "2024-02-25");
assert.equal(week.days.at(-1)?.day, today);
assert.equal(week.days[0].db_size, 150);
assert.equal(week.days[1].db_size, 0);
assert.deepEqual(week.totals, {
  requests: 8_018,
  total_tokens: 1_050,
  input_tokens: 700,
  output_tokens: 280,
  cached_tokens: 350,
  db_size: 250,
});
const month = activityPeriod(rows, storage, today, 30);
const image_day = {
  ...rows[0],
  image_usage: {
    edits: 1,
    generations: 2,
    variations: 0,
    understanding: 3,
    breakdown_reports: 3,
    recovered: 1,
    total_tokens: 140,
    input_image_tokens: 25,
    output_image_tokens: 17,
    input_text_tokens: null,
    output_text_tokens: 0,
  },
};
const image_days = [image_day, { ...image_day, day: earlierDay(today, 7) }];
assert.equal(imageActivity(rows, today, 30), undefined);
assert.deepEqual(imageActivity(image_days, today, 7), {
  requests: 6,
  edits: 1,
  generations: 2,
  variations: 0,
  understanding: 3,
  reports: 3,
  recovered: 1,
  total_tokens: 140,
  input_image: 25,
  input_text: undefined,
  output_image: 17,
  output_text: 0,
});
assert.equal(imageActivity(image_days, today, 30)?.input_image, 50);
assert.equal(
  activityPeriod(image_days, undefined, today, 7).totals.total_tokens,
  150,
);
assert.equal(month.days[0].day, "2024-02-02");
assert.equal(month.totals.requests, 8_087);
assert.equal(month.totals.total_tokens, 4_500);
assert.equal(month.totals.db_size, 300);

const gaps = activityPeriod(rows.slice(2), undefined, today, 7);
assert.equal(gaps.days.at(-1)?.requests, undefined);
assert.equal(gaps.days.at(-1)?.total_tokens, undefined);
assert.equal(gaps.days[0].db_size, undefined);
assert.equal(gaps.totals.db_size, undefined);
assert.equal(gaps.totals.requests, 15);
const files_only = activityPeriod([], storage, today, 7);
assert.equal(files_only.totals.requests, undefined);
assert.equal(files_only.totals.total_tokens, undefined);
assert.equal(files_only.totals.db_size, 250);

const idle = rows.map(({ day }) => ({
  day,
  requests: 0,
  input_tokens: 0,
  output_tokens: 0,
  cached_tokens: 0,
  total_tokens: 0,
}));
assert.equal(activityPeriod(idle, undefined, today, 7).totals.total_tokens, 0);
const unreported = {
  day: today,
  requests: 1,
  input_tokens: null,
  output_tokens: null,
  cached_tokens: null,
  total_tokens: null,
};
const unknown = activityPeriod(
  [unreported, ...idle.slice(1)],
  undefined,
  today,
  7,
);
assert.equal(unknown.totals.requests, 1);
assert.equal(unknown.totals.total_tokens, undefined);
const partial = activityPeriod(
  [unreported, ...rows.slice(1)],
  undefined,
  today,
  7,
);
assert.equal(partial.totals.total_tokens, 900);
assert.equal(partial.days.at(-1)?.total_tokens, null);

const request: RequestSummary = {
  day: today,
  row_id: "1",
  request_id: "example",
  ts: 0,
  endpoint: "responses",
  request_classification: null,
  status: 200,
  request_error: null,
  session_id: null,
  account_id: null,
  provider_id: null,
  model: null,
  inbound_req_method: "POST",
  inbound_req_url: null,
  inbound_resp_status: 200,
  outbound_resp_status: null,
};
assert.deepEqual(errorSample({ requests: [], next_cursor: null }), {
  count: 0,
  errors: 0,
  http_429: 0,
  partial: false,
});
assert.deepEqual(
  errorSample({
    requests: [
      request,
      { ...request, request_error: "timed out" },
      { ...request, outbound_resp_status: 429, inbound_resp_status: 502 },
      { ...request, outbound_resp_status: 429, status: 429 },
    ],
    next_cursor: "older",
  }),
  { count: 4, errors: 3, http_429: 2, partial: true },
);

console.log("Trends period and error sample tests passed");
