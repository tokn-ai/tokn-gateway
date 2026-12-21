import assert from "node:assert/strict";
import {
  activityPeriod,
  dayInPeriod,
  earlierDay,
  errorSample,
  imageActivity,
  imageDays,
  imageOperationCount,
  modelUsage,
  operationActivity,
  operationBreakdown,
  trendBatches,
  transcriptionTotals,
} from "./trends";
import { availableDates } from "./investigation-calendar";
import type { RequestSummary, StorageSummary } from "../../lib/types";

const today = "2024-03-02";
for (const range of [7, 30, 365] as const) {
  const dates = trendBatches(today, range).flatMap(({ end_day, days }) =>
    Array.from({ length: days }, (_, i) => earlierDay(end_day, i)),
  );
  assert.deepEqual(
    dates,
    Array.from({ length: range }, (_, i) => earlierDay(today, i)),
  );
  assert.equal(dayInPeriod(dates[range - 1], today, range), dates[range - 1]);
  assert.equal(dayInPeriod(earlierDay(today, range), today, range), today);
  assert.equal(dayInPeriod("2024-03-03", today, range), today);
}
assert.deepEqual(trendBatches(today, 365).slice(0, 2), trendBatches(today, 30));
assert.deepEqual(trendBatches(today, 30).slice(0, 1), trendBatches(today, 7));
// A month read can be followed by any range switch without reusing a
// cache entry for a different interval, including on the 31st.
for (const end of ["2024-01-02", "2024-02-29", "2026-12-19", "2026-12-31"]) {
  const all = trendBatches(end, 365);
  for (const range of [7, 30, 365] as const) {
    const report = trendBatches(end, range);
    const picker = trendBatches(end, range, true);
    assert.deepEqual(picker.slice(0, report.length), report);
    assert.deepEqual(all.slice(0, picker.length), picker);
    assert.equal(
      report.reduce((sum, b) => sum + b.days, 0),
      range,
    );
    const length = Math.max(range, Number(end.slice(-2)));
    assert.deepEqual(
      picker.flatMap(({ end_day, days }) =>
        Array.from({ length: days }, (_, i) => earlierDay(end_day, i)),
      ),
      Array.from({ length }, (_, i) => earlierDay(end, i)),
    );
  }
}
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
    // Three operations, three requests with image inputs, one in both.
    requests: 5,
    inputs: 3,
    edits: 1,
    generations: 2,
    variations: 0,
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
const year_images = [364, 365].map((i) => ({
  ...image_day,
  day: earlierDay(today, i),
}));
assert.equal(imageActivity(year_images, today, 365)?.requests, 5);
assert.equal(imageActivity(year_images, today, 30), undefined);
assert.equal(imageActivity(rows, today, 30), undefined);
assert.deepEqual(imageActivity(image_days, today, 7), {
  requests: 5,
  inputs: 3,
  edits: 1,
  generations: 2,
  variations: 0,
  reports: 3,
  recovered: 1,
  total_tokens: 140,
  input_image: 25,
  input_text: undefined,
  output_image: 17,
  output_text: 0,
});
assert.equal(imageActivity(image_days, today, 30)?.input_image, 50);
assert.equal(imageActivity(image_days, today, 30)?.requests, 10);
assert.equal(imageOperationCount(image_day.image_usage), 3);

const mixed_day = { ...image_day, day: "2026-12-21" };
const input_day = {
  ...mixed_day,
  day: "2026-12-20",
  image_usage: {
    ...image_day.image_usage,
    edits: 0,
    generations: 0,
    requests: 3,
  },
};
const generation_day = {
  ...mixed_day,
  day: "2026-12-01",
  image_usage: { ...image_day.image_usage, inputs: 0, edits: 0, requests: 2 },
};
const calendar_rows = [mixed_day, input_day, generation_day];
const image_dates = imageDays(calendar_rows);
const image_period = {
  start: generation_day.day,
  end: mixed_day.day,
  selected: mixed_day.day,
  saved_days: new Set(calendar_rows.map((row) => row.day)),
  loaded_days: new Set(calendar_rows.map((row) => row.day)),
};
assert.deepEqual(availableDates(image_period, image_dates.inputs), [
  input_day.day,
  mixed_day.day,
]);
assert.deepEqual(availableDates(image_period, image_dates.operations), [
  generation_day.day,
  mixed_day.day,
]);
assert.equal(imageActivity(calendar_rows, mixed_day.day, 7)?.requests, 8);
assert.equal(imageActivity(calendar_rows, mixed_day.day, 7)?.inputs, 6);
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

const model = {
  model: "sample",
  providers: ["one"],
  requests: 1,
  input_tokens: null,
  output_tokens: 0,
  cached_tokens: null,
  total_tokens: null,
};
const history = [
  { ...rows[1], models: [model, { ...model, model: "other", requests: 2 }] },
  {
    ...rows[2],
    models: [
      { ...model, requests: 3, providers: ["two", "one"], total_tokens: 100 },
    ],
  },
  { ...rows[0], models: [{ ...model, requests: 4, total_tokens: 50 }] },
];
assert.deepEqual(modelUsage(history), [
  {
    ...model,
    requests: 8,
    providers: ["one", "two"],
    total_tokens: 150,
    days: new Map(history.map((row) => [row.day, row.models[0]])),
  },
  {
    ...model,
    model: "other",
    requests: 2,
    days: new Map([[rows[1].day, history[0].models[1]]]),
  },
]);
assert.equal(modelUsage(history)[0].days.get(today)?.requests, 4);
const report_models = modelUsage(history.slice(2), history.slice(0, 2));
assert.equal(report_models.length, 1);
assert.equal(report_models[0].requests, 4);
assert.equal(report_models[0].total_tokens, 50);
assert.equal(report_models[0].days.get(rows[2].day)?.requests, 3);
assert.deepEqual(model.providers, ["one"]);
assert.equal(model.total_tokens, null);

const most_recent = "2024-03-19";
const approval = {
  requests: 3,
  failed: 1,
  total_tokens: 80,
  latency_ms: [30, 40, 10],
};
const web = { requests: 1, failed: 0, total_tokens: null, latency_ms: [] };
const operation_rows = [
  { ...history[0], day: most_recent, approval, web, operation_cursor: "a" },
  {
    ...history[1],
    day: "2024-03-13",
    approval: { requests: 1, failed: 0, latency_ms: [1000], total_tokens: 20 },
  },
  { ...history[2], day: "2024-03-14", approval: null, web: null },
];
const calendar_only = [
  {
    ...history[0],
    day: "2024-03-01",
    operation_cursor: "b",
    approval,
    web: { ...web, total_tokens: 0, latency_ms: [50] },
  },
];
const reviews = operationActivity("approval", operation_rows, calendar_only);
assert.equal(reviews.requests, 4);
assert.equal(reviews.failed, 1);
assert.equal(reviews.total_tokens, 100);
assert.equal(reviews.active_days, 2);
assert.equal(reviews.median_ms, 35);
assert.equal(reviews.p95_ms, 1000);
assert.deepEqual(reviews.days.get("2024-03-01"), {
  row: calendar_only[0],
  requests: 3,
  failed: 1,
  total_tokens: 80,
  median_ms: 30,
});
assert.deepEqual(approval.latency_ms, [30, 40, 10]);
const searches = operationActivity("web", operation_rows, calendar_only);
assert.equal(searches.requests, 1);
assert.equal(searches.active_days, 1);
assert.equal(searches.total_tokens, undefined);
assert.equal(searches.median_ms, undefined);
assert.equal(searches.days.get("2024-03-01")?.total_tokens, 0);
assert.equal(operationActivity("web", calendar_only).total_tokens, 0);
assert.equal(operationActivity("approval", history).days.size, 0);

const actions = {
  accepted: 1,
  rejected: 1,
  queries: 4,
  fetches: 2,
  web_classified: 1,
};
const results = {
  [most_recent]: actions,
  "2024-03-01": { ...actions, accepted: 0, rejected: 2, queries: 0 },
};
// The older review has no cursor. It remains unknown, including while
// details for today are still loading or need a retry.
const pending = operationBreakdown("approval", operation_rows, {});
assert.equal(pending.pending, 1);
assert.equal(pending.checked, reviews.requests - 2);
assert.equal(pending.unknown, 1);
assert.equal(pending.available, false);
const unavailable = operationBreakdown("approval", operation_rows, {
  [most_recent]: null,
});
assert.equal(unavailable.errors, 1);
assert.equal(unavailable.pending, 0);
assert.equal(unavailable.unknown, 1);
assert.equal(unavailable.available, false);
const decisions = operationBreakdown("approval", operation_rows, results);
assert.equal(decisions.available, true);
assert.equal(decisions.checked, reviews.requests);
assert.equal(decisions.accepted, 1);
assert.equal(decisions.rejected, 1);
assert.equal(decisions.unknown, 1);
assert.equal(
  decisions.accepted + decisions.rejected + decisions.unknown + reviews.failed,
  reviews.requests,
);
const extra = reviews.days.get("2024-03-01")!.row;
assert.equal(operationBreakdown("approval", [extra], results).rejected, 2);
assert.equal(
  operationBreakdown("approval", [extra], { "2024-03-01": null }).errors,
  1,
);
assert.equal(decisions.errors, 0);

// Failures need no decision lookup. Web actions can be batched and
// can still be counted on a failed request.
const failed_row = {
  ...operation_rows[0],
  approval: { ...approval, failed: approval.requests },
  web: { ...web, failed: 1 },
};
const failed_reviews = operationBreakdown("approval", [failed_row], {});
assert.equal(failed_reviews.available, true);
assert.equal(failed_reviews.pending, 0);
assert.equal(failed_reviews.unknown, 0);
const attempts = operationBreakdown("web", [failed_row], results);
assert.equal(attempts.queries, 4);
assert.equal(attempts.fetches, 2);
assert.equal(attempts.checked, 1);
assert.equal(attempts.unknown, 0);
const only_fetches = operationBreakdown("web", [extra], results);
assert.equal(only_fetches.available, true);
assert.equal(only_fetches.queries, 0);
const missing_log = operationBreakdown("web", operation_rows, {
  [most_recent]: { ...actions, queries: 0, fetches: 0, web_classified: 0 },
});
assert.equal(missing_log.available, false);
assert.equal(missing_log.unknown, 1);
assert.equal(missing_log.errors, 0);
const picker = {
  start: "2024-03-01",
  end: most_recent,
  selected: most_recent,
  saved_days: new Set(["2024-03-01", "2024-03-13", "2024-03-14"]),
  loaded_days: new Set([...reviews.days.keys(), "2024-03-14"]),
};
assert.deepEqual(availableDates(picker, reviews.days), [
  "2024-03-01",
  "2024-03-13",
]);
assert.deepEqual(availableDates(picker, searches.days), ["2024-03-01"]);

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
