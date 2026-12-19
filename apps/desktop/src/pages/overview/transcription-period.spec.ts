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
assert.deepEqual(transcriptionDays(today, 7, storage, ""), [today, prior(6)]);
assert.deepEqual(transcriptionDays(today, 30, storage, ""), [
  today,
  prior(6),
  prior(7),
  prior(29),
]);
assert.deepEqual(transcriptionDays(today, 365, storage, ""), [
  today,
  prior(6),
  prior(7),
  prior(29),
  prior(30),
  prior(364),
]);
assert.deepEqual(
  transcriptionDays(today, 365, { ...storage, days: [] }, ""),
  [],
);
assert.equal(transcriptionDays(today, 365, undefined, ""), undefined);
assert.deepEqual(
  transcriptionDays(today, 7, undefined, "Unavailable"),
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
console.log("Transcription period tests passed");
