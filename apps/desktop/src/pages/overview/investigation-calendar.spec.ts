import assert from "node:assert/strict";
import {
  adjacentMonthDay,
  availableDates,
  calendarStart,
  calendarKeyDay,
  initialCalendarDay,
  monthDays,
} from "./investigation-calendar";

const february = monthDays("2024-02-18");
const saved_days = new Set([
  "2024-01-31",
  "2024-02-03",
  "2024-02-07",
  "2024-02-10",
  "2024-03-01",
]);
const period = {
  start: "2024-02-01",
  end: "2024-02-29",
  selected: "2024-02-07",
  loaded_days: saved_days,
  saved_days,
};
const matches = new Map(
  ["2024-03-01", "2024-02-10", "2024-02-05", "2024-02-03", "2024-01-31"].map(
    (day) => [day, 1],
  ),
);
assert.deepEqual(availableDates(period, matches), ["2024-02-03", "2024-02-10"]);
assert.equal(calendarStart("2024-02-23", "2024-02-29"), "2024-02-01");
assert.equal(calendarStart("2023-12-29", "2024-01-04"), "2023-12-29");
const olderSelection = { ...period, selected: "2024-01-31" };
assert.equal(
  initialCalendarDay(["2024-01-31", "2024-02-03"], olderSelection),
  "2024-02-03",
);
assert.equal(initialCalendarDay(["2024-01-31"], olderSelection), "2024-02-29");
assert.equal(
  initialCalendarDay(["2024-02-07", "2024-02-10"], period),
  "2024-02-07",
);
assert.equal(initialCalendarDay([], period), period.end);
assert.deepEqual(
  availableDates({ ...period, saved_days: undefined }, matches),
  [],
);
assert.equal(february.length, 42);
assert.deepEqual(february.slice(0, 5), [null, null, null, null, "2024-02-01"]);
assert.equal(february[32], "2024-02-29");
assert.ok(february.slice(33).every((day) => day === null));
assert.equal(monthDays("2023-02-03").filter(Boolean).length, 28);
assert.equal(monthDays("2024-12-31")[0], "2024-12-01");
assert.equal(monthDays("2025-03-31")[36], "2025-03-31");

const dates = [
  "2023-12-31",
  "2024-02-01",
  "2024-02-12",
  "2024-02-19",
  "2024-02-27",
  "2024-02-29",
  "2024-04-17",
  "2024-04-21",
];
assert.equal(adjacentMonthDay(dates, "2023-12-31", 1), "2024-02-29");
assert.equal(adjacentMonthDay(dates, "2024-02-01", -1), "2023-12-31");
assert.equal(adjacentMonthDay(dates, "2024-02-19", 1), "2024-04-17");
assert.equal(adjacentMonthDay(dates, "2024-04-21", -1), "2024-02-19");
assert.equal(adjacentMonthDay(dates, "2024-04-17", 1), undefined);
assert.equal(adjacentMonthDay(dates, "2023-12-31", -1), undefined);
assert.equal(adjacentMonthDay([], "2024-02-12", 1), undefined);

for (const [key, expected] of [
  ["ArrowLeft", "2024-02-12"],
  ["ArrowRight", "2024-02-27"],
  ["ArrowUp", "2024-02-12"],
  ["ArrowDown", "2024-02-27"],
  ["Home", "2024-02-01"],
  ["End", "2024-02-29"],
  ["PageUp", "2023-12-31"],
  ["PageDown", "2024-04-17"],
]) {
  assert.equal(calendarKeyDay(dates, "2024-02-19", key), expected);
}
assert.equal(calendarKeyDay(dates, "2024-02-29", "ArrowUp"), "2024-02-19");
assert.equal(calendarKeyDay(dates, "2024-02-29", "ArrowDown"), "2024-04-17");
assert.equal(calendarKeyDay(dates, "2024-02-19", "Tab"), undefined);
for (const key of ["ArrowLeft", "ArrowUp", "PageUp"]) {
  assert.equal(calendarKeyDay(dates, dates[0], key), dates[0]);
}
for (const key of ["ArrowRight", "ArrowDown", "PageDown"]) {
  assert.equal(calendarKeyDay(dates, dates[7], key), dates[7]);
}
console.log("Investigation calendar tests passed");
