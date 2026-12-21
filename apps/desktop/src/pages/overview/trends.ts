import { requestOutcome } from "../../inspect/format";
import type {
  DailyActivity,
  ImageActivity,
  OperationActivity,
  OperationBreakdown,
  RequestFilters,
  RequestPage,
  StorageSummary,
  TranscriptionActivity,
  TrendDay,
  TrendModel,
} from "../../lib/types";

export type TrendRange = 7 | 30 | 365;
export type TrendMetric = "requests" | "total_tokens" | "db_size";
export type TrendOperation = "approval" | "web";
export type OpenDay = (day: string, filters?: Partial<RequestFilters>) => void;

export function earlierDay(day: string, count: number) {
  return new Date(Date.parse(day) - count * 86_400_000)
    .toISOString()
    .slice(0, 10);
}

export function dayInPeriod(day: string, today: string, range: TrendRange) {
  return day <= today && day >= earlierDay(today, range - 1) ? day : today;
}

// Split at each selectable range and the first UTC day of the month. This
// keeps the same end_day cache key from ever referring to two batch sizes.
export function trendBatches(
  today: string,
  range: TrendRange,
  include_month = false,
) {
  const month_days = Number(today.slice(-2));
  const length = include_month ? Math.max(month_days, range) : range;
  const batches = [];
  for (let offset = 0; offset < length;) {
    const boundary = offset === 0 ? 7 : offset < 30 ? 30 : offset + 30;
    const end = Math.min(
      length,
      boundary,
      month_days > Math.max(7, offset) ? month_days : length,
    );
    batches.push({ end_day: earlierDay(today, offset), days: end - offset });
    offset = end;
  }
  return batches;
}

export function modelUsage(rows: TrendDay[], calendar_only: TrendDay[] = []) {
  const models = new Map<
    string,
    TrendModel & { days: Map<string, TrendModel> }
  >();
  for (const { day, models: daily } of rows) {
    for (const model of daily) {
      const current = models.get(model.model);
      if (!current) {
        models.set(model.model, {
          ...model,
          providers: [...model.providers],
          days: new Map([[day, model]]),
        });
        continue;
      }
      for (const provider of model.providers) {
        if (!current.providers.includes(provider))
          current.providers.push(provider);
      }
      current.requests += model.requests;
      for (const key of [
        "input_tokens",
        "output_tokens",
        "cached_tokens",
        "total_tokens",
      ] as const) {
        if (model[key] != null) current[key] = (current[key] ?? 0) + model[key];
      }
      current.days.set(day, model);
    }
  }
  // Earlier dates can be investigated without changing rankings or totals.
  for (const { day, models: daily } of calendar_only) {
    for (const model of daily) models.get(model.model)?.days.set(day, model);
  }
  return [...models.values()].sort(
    (left, right) =>
      right.requests - left.requests || left.model.localeCompare(right.model),
  );
}

export function activityPeriod(
  rows: DailyActivity[] | undefined,
  storage: StorageSummary | undefined,
  today: string,
  length: TrendRange,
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
  function sum(
    key: Exclude<keyof DailyActivity, "day" | "image_usage"> | "db_size",
  ) {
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

export function imageActivity(
  rows: DailyActivity[],
  today: string,
  range: TrendRange,
) {
  const start = earlierDay(today, range - 1);
  const reports = rows.flatMap((row) =>
    row.image_usage && row.day >= start && row.day <= today
      ? [row.image_usage]
      : [],
  );
  if (!reports.length) return;
  function sum(key: keyof ImageActivity) {
    const counts = reports.flatMap((row) => row[key] ?? []);
    return counts.length ? counts.reduce((a, b) => a + b) : undefined;
  }
  return {
    // One request can contain an image and generate another.
    requests: sum("requests") ?? 0,
    inputs: sum("inputs") ?? 0,
    edits: sum("edits") ?? 0,
    generations: sum("generations") ?? 0,
    variations: sum("variations") ?? 0,
    reports: sum("breakdown_reports") ?? 0,
    recovered: sum("recovered") ?? 0,
    total_tokens: sum("total_tokens"),
    input_image: sum("input_image_tokens"),
    input_text: sum("input_text_tokens"),
    output_image: sum("output_image_tokens"),
    output_text: sum("output_text_tokens"),
  };
}

export function imageOperationCount(
  activity: Pick<ImageActivity, "edits" | "generations" | "variations">,
) {
  return activity.edits + activity.generations + activity.variations;
}

// The calendars include the whole current month. Each needs only the days
// on which its own Investigate filter would match a request.
export function imageDays(rows: DailyActivity[]) {
  const inputs = new Map<string, ImageActivity>();
  const operations = new Map<string, ImageActivity>();
  for (const { day, image_usage } of rows) {
    if (!image_usage) continue;
    if (image_usage.inputs) inputs.set(day, image_usage);
    if (imageOperationCount(image_usage)) operations.set(day, image_usage);
  }
  return { inputs, operations };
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

function latencyPercentiles(rows: { latency_ms: number[] }[]) {
  const timings = rows.flatMap((row) => row.latency_ms).sort((a, b) => a - b);
  const middle = Math.floor(timings.length / 2);
  const median_ms = !timings.length
    ? undefined
    : timings.length % 2
      ? timings[middle]
      : (timings[middle - 1] + timings[middle]) / 2;
  return { median_ms, p95_ms: timings[Math.ceil(timings.length * 0.95) - 1] };
}

export function operationActivity(
  operation: TrendOperation,
  rows: TrendDay[],
  calendar_only: TrendDay[] = [],
) {
  const reports: OperationActivity[] = [];
  let requests = 0;
  let failed = 0;
  let total_tokens: number | undefined;
  for (const row of rows) {
    const activity = row[operation];
    if (!activity?.requests) continue;
    reports.push(activity);
    requests += activity.requests;
    failed += activity.failed;
    if (activity.total_tokens != null)
      total_tokens = (total_tokens ?? 0) + activity.total_tokens;
  }
  // The picker can include older days this month. Keep those separate from
  // both the selected period's counts and its latency distribution.
  const days = new Map(
    rows.concat(calendar_only).flatMap((row) => {
      const activity = row[operation];
      if (!activity?.requests) return [];
      const { requests, failed, total_tokens } = activity;
      const { median_ms } = latencyPercentiles([activity]);
      return [
        [row.day, { row, requests, failed, total_tokens, median_ms }] as const,
      ];
    }),
  );
  return {
    requests,
    failed,
    total_tokens,
    active_days: reports.length,
    ...latencyPercentiles(reports),
    days,
  };
}

export type OperationResults = Readonly<
  Record<string, OperationBreakdown | null>
>;

// Reads arrive one day at a time. Keep this separate from the latency sort.
export function operationBreakdown(
  operation: TrendOperation,
  rows: TrendDay[],
  results: OperationResults,
) {
  let accepted = 0;
  let rejected = 0;
  let queries = 0;
  let fetches = 0;
  let unknown = 0;
  let pending = 0;
  let errors = 0;
  let classified = 0;
  let checked = 0;
  for (const row of rows) {
    const activity = row[operation];
    if (!activity?.requests) continue;
    // A failed review has no decision. A failed Web request can still
    // contain several attempted queries or fetches.
    const eligible =
      activity.requests - (operation === "approval" ? activity.failed : 0);
    checked += activity.requests - eligible;
    if (!eligible) continue;
    const result = results[row.day];
    if (!row.operation_cursor) {
      unknown += eligible;
    } else if (result === undefined) {
      pending++;
      continue;
    } else if (result === null) {
      errors++;
      continue;
    } else if (operation === "approval") {
      accepted += result.accepted;
      rejected += result.rejected;
      classified += result.accepted + result.rejected;
      unknown += eligible - result.accepted - result.rejected;
    } else {
      queries += result.queries;
      fetches += result.fetches;
      classified += result.web_classified;
      unknown += eligible - result.web_classified;
    }
    checked += eligible;
  }
  const available = classified > 0 || !(pending || errors || unknown);
  return {
    accepted,
    rejected,
    queries,
    fetches,
    unknown,
    checked,
    pending,
    errors,
    available,
  };
}

export function transcriptionTotals(rows: TranscriptionActivity[]) {
  const sum = (key: "with_text" | "empty" | "unavailable" | "failed") =>
    rows.reduce((total, row) => total + row[key], 0);
  const with_text = sum("with_text");
  const empty = sum("empty");
  const unavailable = sum("unavailable");
  const failed = sum("failed");
  return {
    requests: with_text + empty + unavailable + failed,
    with_text,
    empty,
    unavailable,
    failed,
    ...latencyPercentiles(rows),
  };
}
