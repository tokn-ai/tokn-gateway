const month = (day: string) => day.slice(0, 7);

export interface InvestigationPeriod {
  start: string;
  end: string;
  selected: string;
  saved_days?: ReadonlySet<string>;
  loaded_days: ReadonlySet<string>;
  onPickerChange?: (open: boolean) => void;
  pending?: boolean;
  retry?: () => void;
}

export function calendarStart(first: string, today: string) {
  const start = month(today) + "-01";
  return first < start ? first : start;
}

export function initialCalendarDay(
  dates: string[],
  { selected, end }: InvestigationPeriod,
) {
  const current = dates.filter((day) => month(day) === month(end));
  return current.includes(selected) ? selected : (current.at(-1) ?? end);
}

// Usage can outlive the request log. Only offer days with matching activity
// and a log we can open. A successful transcription read is itself a log read.
export function availableDates(
  period: InvestigationPeriod,
  matches: ReadonlyMap<string, unknown>,
) {
  return [...matches.keys()]
    .filter(
      (day) =>
        day >= period.start && day <= period.end && period.saved_days?.has(day),
    )
    .sort();
}

export function monthDays(day: string): (string | null)[] {
  const prefix = month(day);
  const first = new Date(`${prefix}-01`);
  const offset = first.getUTCDay();
  const last = new Date(first);
  last.setUTCMonth(first.getUTCMonth() + 1, 0);
  const count = last.getUTCDate();
  return Array.from({ length: 42 }, (_, index) => {
    const date = index - offset + 1;
    return date < 1 || date > count
      ? null
      : `${prefix}-${String(date).padStart(2, "0")}`;
  });
}

// Available ISO dates are ordered oldest first. Keep the earlier date on a tie.
function closest(dates: string[], distance: (date: string) => number) {
  let nearest: string | undefined;
  let best = Infinity;
  for (const date of dates) {
    const delta = Math.abs(distance(date));
    if (delta < best) {
      nearest = date;
      best = delta;
    }
  }
  return nearest;
}

export function adjacentMonthDay(
  dates: string[],
  day: string,
  direction: -1 | 1,
): string | undefined {
  const current = month(day);
  const next =
    direction === 1
      ? dates.find((date) => month(date) > current)
      : dates.filter((date) => month(date) < current).at(-1);
  if (!next) return;
  const target = month(next);
  return closest(
    dates.filter((date) => month(date) === target),
    (date) => Number(date.slice(-2)) - Number(day.slice(-2)),
  );
}

export function calendarKeyDay(
  dates: string[],
  day: string,
  key: string,
): string | undefined {
  switch (key) {
    case "ArrowLeft":
      return dates.filter((date) => date < day).at(-1) ?? day;
    case "ArrowRight":
      return dates.find((date) => date > day) ?? day;
    case "ArrowUp":
    case "ArrowDown": {
      const up = key === "ArrowUp";
      const target = Date.parse(day) + (up ? -7 : 7) * 86_400_000;
      const choices = dates.filter((date) => (up ? date < day : date > day));
      return closest(choices, (date) => Date.parse(date) - target) ?? day;
    }
    case "Home":
    case "End": {
      const choices = dates.filter((date) => month(date) === month(day));
      return choices.at(key === "Home" ? 0 : -1) ?? day;
    }
    case "PageUp":
    case "PageDown":
      return adjacentMonthDay(dates, day, key === "PageUp" ? -1 : 1) ?? day;
  }
}
