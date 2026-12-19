import assert from "node:assert/strict";
import type { StorageSummary } from "../../lib/types";
import { transcriptionDays, transcriptionPeriod } from "./transcription-period";
import { earlierDay } from "./trends";

const today = "2024-03-02";
const prior = (offset: number) => earlierDay(today, offset);
const storage: StorageSummary = {
  usage_bytes: 0,
  sessions_bytes: 0,
  request_bytes: 1,
  archive_bytes: 10,
  days: [365, 364, 30, 29, 7, 6, 0, 0, -1].map((offset) => ({
    day: prior(offset),
    request_bytes: offset ? 0 : 1,
    archive_bytes: offset ? 1 : 0,
  })),
};
const crossover = transcriptionDays(today, 7, storage, "");
assert.deepEqual(crossover?.report, [today, prior(6)]);
assert.deepEqual(crossover?.calendar, crossover?.report);
assert.deepEqual(transcriptionDays(today, 30, storage, "")?.report, [
  today,
  prior(6),
  prior(7),
  prior(29),
]);
assert.deepEqual(transcriptionDays(today, 365, storage, "")?.report, [
  today,
  prior(6),
  prior(7),
  prior(29),
  prior(30),
  prior(364),
]);
assert.deepEqual(transcriptionDays(today, 365, { ...storage, days: [] }, ""), {
  report: [],
  calendar: [],
});
assert.equal(transcriptionDays(today, 365, undefined, ""), undefined);
assert.deepEqual(
  transcriptionDays(today, 7, undefined, "Unavailable")?.report,
  [0, 1, 2, 3, 4, 5, 6].map(prior),
);

const idle = {
  with_text: 0,
  empty: 0,
  failed: 0,
  unavailable: 0,
  latency_ms: [],
};
const results = {
  [today]: { ...idle, empty: 1, latency_ms: [50] },
  [prior(1)]: idle,
  [prior(2)]: null,
  [prior(6)]: { ...idle, failed: 1, latency_ms: [100] },
  [prior(7)]: { ...idle, unavailable: 1, latency_ms: [150] },
  [prior(8)]: null,
};
const week = transcriptionPeriod([0, 1, 2, 3, 6].map(prior), results);
assert.equal(week.checked, 4);
assert.deepEqual(week.errors, [prior(2)]);
assert.deepEqual([...week.recordings.keys()], [today, prior(6)]);
assert.equal(week.recordings.get(prior(6))?.failed, 1);
assert.equal(week.totals.requests, 2);
assert.equal(week.totals.median_ms, 75);
const longer = transcriptionPeriod([0, 1, 2, 3, 6, 7, 8].map(prior), results);
assert.deepEqual(longer.errors, [prior(2), prior(8)]);
assert.deepEqual([...longer.recordings.keys()], [today, prior(6), prior(7)]);
assert.equal(longer.totals.requests, 3);
assert.equal(longer.totals.median_ms, 100);

// An empty report can still open recordings earlier in the same UTC month.
const december = transcriptionDays(
  "2026-12-19",
  7,
  {
    ...storage,
    days: [
      "2026-11-30",
      "2026-12-01",
      "2026-12-12",
      "2026-12-13",
      "2026-12-20",
    ].map((day) => ({
      day,
      request_bytes: 0,
      archive_bytes: 1,
    })),
  },
  "",
);
assert.deepEqual(december?.report, ["2026-12-13"]);
assert.deepEqual(december?.calendar, [
  "2026-12-13",
  "2026-12-12",
  "2026-12-01",
]);
const cached = {
  "2026-12-13": idle,
  "2026-12-12": { ...idle, with_text: 2, latency_ms: [100, 200] },
  "2026-12-01": null,
};
assert.ok(december);
const summary = transcriptionPeriod(december.report, cached);
const picker = transcriptionPeriod(december.calendar, cached);
assert.equal(summary.checked, 1);
assert.equal(summary.totals.requests, 0);
assert.equal(summary.totals.median_ms, undefined);
assert.deepEqual(summary.errors, []);
assert.equal(summary.recordings.size, 0);
assert.equal(picker.checked, 3);
assert.deepEqual([...picker.recordings.keys()], ["2026-12-12"]);
assert.deepEqual(picker.errors, ["2026-12-01"]);

// On listing failure we can still probe individual logs. A 30-day window on
// the 31st excludes the first day of the month from summary totals only.
const march = transcriptionDays("2024-03-31", 30, undefined, "Unavailable");
assert.equal(march?.report.at(-1), "2024-03-02");
assert.equal(march?.calendar.at(-1), "2024-03-01");
const leap = transcriptionDays("2024-02-29", 7, undefined, "Unavailable");
assert.equal(leap?.report.length, 7);
assert.equal(leap?.calendar.length, 29);
assert.equal(leap?.calendar.at(-1), "2024-02-01");
console.log("Transcription period tests passed");
