import type { activityPeriod, TrendMetric } from "./trends";

export const activity_day_count = 365;

export type ActivityDays = ReturnType<typeof activityPeriod>["days"];

export type ActivityValue = {
  day: string;
  value: number | undefined;
};

export function chartValues(
  days: ActivityDays,
  metric: TrendMetric,
): ActivityValue[] {
  return days.map((entry) => ({
    day: entry.day,
    // Idle days have no token usage. Active days may be missing a report.
    value:
      metric === "total_tokens" && entry.requests === 0
        ? 0
        : (entry[metric] ?? undefined),
  }));
}

const month_name = new Intl.DateTimeFormat(undefined, {
  month: "short",
  timeZone: "UTC",
});

// The period already includes a slot for every UTC day, even for missing data.
export function buildActivityCalendar(values: ActivityValue[]) {
  const first_weekday = new Date(values[0].day).getUTCDay();
  const months: { label: string; week: number }[] = [];
  const peak = Math.max(...values.map(({ value }) => value ?? 0));
  let streak = 0;
  let longest = 0;
  let missing = false;
  const days = values.map(({ day, value }, index) => {
    const position = first_weekday + index;
    const week = Math.floor(position / 7);
    const weekday = position % 7;
    if (day.endsWith("-01")) {
      months.push({ label: month_name.format(new Date(day)), week });
    }
    if (value == null) missing = true;
    if (value) {
      streak++;
      longest = Math.max(longest, streak);
    } else if (index !== values.length - 1) {
      // Keep yesterday's streak alive while today is still open.
      streak = 0;
    }

    // A square-root scale keeps small days visible across counts and bytes.
    const level = value ? Math.ceil(4 * Math.sqrt(value / peak)) : value;
    return { day, week, weekday, level };
  });
  return {
    days,
    months,
    weeks: days[days.length - 1].week + 1,
    missing,
    current_streak: missing ? undefined : streak,
    longest_streak: missing ? undefined : longest,
  };
}

export function activityDayForKey(
  index: number,
  length: number,
  key: string,
  weekday?: number,
) {
  let next = index;
  switch (key) {
    case "ArrowLeft":
      next -= weekday == null ? 1 : 7;
      break;
    case "ArrowRight":
      next += weekday == null ? 1 : 7;
      break;
    case "ArrowUp":
      if (weekday == null) return null;
      if (weekday > 0) next--;
      break;
    case "ArrowDown":
      if (weekday == null) return null;
      if (weekday < 6) next++;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = length - 1;
      break;
    default:
      return null;
  }
  return next >= 0 && next < length ? next : index;
}

// Choose readable integer intervals, using the same binary units as formatBytes.
export function axisTicks(maximum: number, bytes: boolean) {
  const peak = Math.max(1, maximum);
  const unit = bytes ? 1024 ** Math.floor(Math.log2(peak) / 10) : 1;
  const target = peak / (4 * unit);
  const magnitude = 10 ** Math.floor(Math.log10(target));
  const multiple = [1, 2, 2.5, 5].find((n) => n * magnitude >= target) ?? 10;
  const step = Math.max(1, Math.round(unit * magnitude * multiple));
  const count = Math.ceil(peak / step);
  return Array.from(
    { length: count + 1 },
    (_, index) => (count - index) * step,
  );
}
