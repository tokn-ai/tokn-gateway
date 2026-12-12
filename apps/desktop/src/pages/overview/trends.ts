import { requestOutcome } from "../../inspect/format";
import type { DailyActivity, RequestPage } from "../../lib/types";

export function earlierDay(day: string, count: number) {
  return new Date(Date.parse(day) - count * 86_400_000)
    .toISOString()
    .slice(0, 10);
}

// Compare completed UTC periods only. A missing date is a gap, even if
// the rest of the window contains legitimate zero counts.
export function comparePeriods(
  rows: DailyActivity[],
  today: string,
  length: 7 | 30,
) {
  const counts = new Map(rows.map(({ day, requests }) => [day, requests]));
  const days = Array.from({ length }, (_, index) => {
    const day = earlierDay(today, length - index);
    const previous_day = earlierDay(day, length);
    return {
      day,
      previous_day,
      requests: counts.get(day),
      prior: counts.get(previous_day),
    };
  });
  const covered = days.filter((day) => day.requests !== undefined).length;
  const comparable =
    covered === length && days.every((day) => day.prior !== undefined);
  const total = days.reduce((sum, day) => sum + (day.requests ?? 0), 0);
  const previous = comparable
    ? days.reduce((sum, day) => sum + (day.prior ?? 0), 0)
    : undefined;
  return {
    days,
    total,
    previous,
    covered,
    change: previous ? (total - previous) / previous : undefined,
  };
}

export function errorSample({ requests, next_cursor }: RequestPage) {
  const errors = requests.filter((row) => requestOutcome(row).tone === "error");
  const limited = errors.filter((row) =>
    [row.inbound_resp_status, row.outbound_resp_status, row.status].includes(
      429,
    ),
  );
  return {
    count: requests.length,
    errors: errors.length,
    http_429: limited.length,
    partial: next_cursor !== null,
  };
}
