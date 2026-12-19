import assert from "node:assert/strict";
import {
  activity_day_count,
  activityDayForKey,
  axisTicks,
  buildActivityCalendar,
  chartValues,
} from "./activity-calendar";
import { activityPeriod } from "./trends";

const idle = {
  day: "2026-12-01",
  requests: 0,
  total_tokens: null,
  input_tokens: null,
  output_tokens: null,
  cached_tokens: null,
};
const unreported = { ...idle, day: "2026-12-02", requests: 1 };
const reported = { ...unreported, day: "2026-12-03", total_tokens: 42 };
const week = activityPeriod(
  [idle, unreported, reported],
  undefined,
  reported.day,
  7,
);
assert.deepEqual(
  chartValues(week.days, "total_tokens")
    .slice(-4)
    .map(({ value }) => value),
  [undefined, 0, undefined, 42],
);
assert.deepEqual(
  chartValues(week.days, "requests")
    .slice(-4)
    .map(({ value }) => value),
  [undefined, 0, 1, 1],
);
assert.equal(chartValues(week.days, "db_size").at(-1)?.value, undefined);
assert.equal(chartValues([{ ...reported, db_size: 0 }], "db_size")[0].value, 0);

function calendarEndingIn(
  values: (number | undefined)[],
  today = "2026-12-02",
) {
  const period = activityPeriod(
    undefined,
    undefined,
    today,
    activity_day_count,
  );
  const first = period.days.length - values.length;
  return buildActivityCalendar(
    period.days.map(({ day }, index) => ({
      day,
      value: index < first ? 0 : values[index - first],
    })),
  );
}

const calendar = calendarEndingIn([16, 4, 1, 0, 3, 0]);
assert.equal(calendar.days.length, 365);
assert.deepEqual(calendar.days[0], {
  day: "2025-12-03",
  weekday: 3,
  week: 0,
  level: 0,
});
assert.equal(calendar.days.at(-1)?.day, "2026-12-02");
assert.equal(calendar.weeks, 53);
assert.equal(calendar.months.length, 12);
assert.equal(calendar.months.at(-1)?.week, 52);
assert.equal(calendar.current_streak, 1);
assert.equal(calendar.longest_streak, 3);
assert.equal(calendar.missing, false);
assert.deepEqual(
  calendar.days.slice(-6).map(({ level }) => level),
  [4, 2, 1, 0, 2, 0],
);

const today_active = calendarEndingIn([2, 1, 3, 1]);
assert.equal(today_active.current_streak, 4);
assert.equal(today_active.longest_streak, 4);

const older = calendarEndingIn([3, 0, 0]);
assert.equal(older.current_streak, 0);
assert.equal(older.longest_streak, 1);

const empty = calendarEndingIn([], "2024-03-01");
assert.equal(empty.current_streak, 0);
assert.equal(empty.longest_streak, 0);
assert.equal(empty.days.at(-2)?.day, "2024-02-29");
assert.ok(empty.days.every(({ level }) => level === 0));

const incomplete = calendarEndingIn([1, undefined, 1, 0]);
assert.equal(incomplete.missing, true);
assert.equal(incomplete.days.at(-3)?.level, undefined);
assert.equal(incomplete.days.at(-1)?.level, 0);
assert.equal(incomplete.current_streak, undefined);
assert.equal(incomplete.longest_streak, undefined);

const sizes = calendarEndingIn([1024 ** 2, 1024 ** 3, 1024 ** 4]);
assert.deepEqual(
  sizes.days.slice(-3).map(({ level }) => level),
  [1, 1, 4],
);

assert.equal(activityDayForKey(9, 365, "ArrowLeft", 5), 2);
assert.equal(activityDayForKey(9, 365, "ArrowRight", 5), 16);
assert.equal(activityDayForKey(9, 365, "ArrowUp", 5), 8);
assert.equal(activityDayForKey(9, 365, "ArrowDown", 5), 10);
assert.equal(activityDayForKey(9, 365, "Home", 5), 0);
assert.equal(activityDayForKey(9, 365, "End", 5), 364);
assert.equal(activityDayForKey(9, 365, "Tab", 5), null);
assert.equal(activityDayForKey(3, 365, "ArrowDown", 6), 3);
assert.equal(activityDayForKey(4, 365, "ArrowUp", 0), 4);
assert.equal(activityDayForKey(0, 365, "ArrowLeft", 3), 0);
assert.equal(activityDayForKey(364, 365, "ArrowRight", 3), 364);
assert.equal(activityDayForKey(6, 7, "ArrowRight"), 6);
assert.equal(activityDayForKey(0, 7, "ArrowLeft"), 0);
assert.equal(activityDayForKey(1, 7, "ArrowLeft"), 0);
assert.equal(activityDayForKey(0, 30, "ArrowRight"), 1);
assert.equal(activityDayForKey(5, 30, "End"), 29);
assert.equal(activityDayForKey(5, 30, "Home"), 0);
assert.equal(activityDayForKey(5, 30, "ArrowDown"), null);

assert.deepEqual(axisTicks(0, false), [1, 0]);
assert.deepEqual(axisTicks(3, false), [3, 2, 1, 0]);
assert.deepEqual(axisTicks(76_321, false), [80_000, 60_000, 40_000, 20_000, 0]);
assert.deepEqual(axisTicks(1024, true), [1024, 768, 512, 256, 0]);
assert.deepEqual(
  axisTicks(7 * 1024 ** 2, true),
  [8, 6, 4, 2, 0].map((n) => n * 1024 ** 2),
);

console.log("Activity chart tests passed");
