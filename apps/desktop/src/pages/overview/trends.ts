import { requestOutcome } from "../../inspect/format";
import type {
  DailyActivity,
  RequestPage,
  StorageSummary,
} from "../../lib/types";

export function earlierDay(day: string, count: number) {
  return new Date(Date.parse(day) - count * 86_400_000)
    .toISOString()
    .slice(0, 10);
}

export function activityPeriod(
  rows: DailyActivity[] | undefined,
  storage: StorageSummary | undefined,
  today: string,
  length: 7 | 30,
) {
  const activity = new Map(rows?.map((row) => [row.day, row]));
  const sizes = new Map(
    storage?.days.map(({ day, request_bytes, archive_bytes }) => [
      day,
      request_bytes + archive_bytes,
    ]),
  );
  const days = Array.from({ length }, (_, index) => {
    const day = earlierDay(today, length - 1 - index);
    // An absent file takes no space. An absent activity row is a gap.
    return {
      ...activity.get(day),
      day,
      db_size: storage && (sizes.get(day) ?? 0),
    };
  });

  // Zero-token idle days must not mask missing provider reports.
  const idle = days.every((day) => day.requests === 0);
  function sum(key: Exclude<keyof DailyActivity, "day"> | "db_size") {
    const is_token_count = key !== "requests" && key !== "db_size";
    if (is_token_count && idle) return 0;
    let total: number | undefined;
    for (const day of days) {
      if (is_token_count && !day.requests) continue;
      const value = day[key];
      if (value != null) total = (total ?? 0) + value;
    }
    return total;
  }
  return {
    days,
    totals: {
      requests: sum("requests"),
      total_tokens: sum("total_tokens"),
      input_tokens: sum("input_tokens"),
      output_tokens: sum("output_tokens"),
      cached_tokens: sum("cached_tokens"),
      db_size: sum("db_size"),
    },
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
