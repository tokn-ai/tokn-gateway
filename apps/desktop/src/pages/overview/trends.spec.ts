import assert from "node:assert/strict";
import { comparePeriods, earlierDay, errorSample } from "./trends";
import type { RequestSummary } from "../../lib/types";

const today = "2024-03-02";
const rows = Array.from({ length: 61 }, (_, offset) => ({
  day: earlierDay(today, offset),
  requests: offset === 0 ? 8_000 : offset <= 7 ? 3 : 1,
}));
const week = comparePeriods(rows, today, 7);
assert.equal(week.days[0].day, "2024-02-24");
assert.equal(week.days.at(-1)?.day, "2024-03-01");
assert.equal(week.days.at(-1)?.previous_day, "2024-02-23");
assert.equal(week.total, 21);
assert.equal(week.previous, 7);
assert.equal(week.change, 2);
assert.equal(comparePeriods(rows, today, 30).total, 44);
assert.equal(comparePeriods(rows, today, 30).previous, 30);
const sparse = comparePeriods(rows.slice(2), today, 7);
assert.equal(sparse.covered, 6);
assert.equal(sparse.days.at(-1)?.requests, undefined);
assert.equal(sparse.previous, undefined);
assert.equal(sparse.change, undefined);
assert.equal(comparePeriods(rows.slice(0, 11), today, 7).change, undefined);
const zeros = comparePeriods(
  rows.map((row) => ({ ...row, requests: 0 })),
  today,
  7,
);
assert.equal(zeros.previous, 0);
assert.equal(zeros.change, undefined);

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
