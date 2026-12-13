import type {
  LiveSnapshot,
  RecordedRequest,
  RequestProgress,
} from "../../lib/types";

export type FeedRow = (RequestProgress | RecordedRequest) & {
  active: boolean;
  recorded?: RecordedRequest;
  speed: number | null;
  tokens: number | null;
};

function feedRow(
  request: RequestProgress | RecordedRequest,
  recorded?: RecordedRequest,
): FeedRow {
  const { elapsed_ms, received_bytes, input_tokens, output_tokens } = request;
  // Match the terminal's average receive rate and short-request cutoff.
  const speed =
    received_bytes !== null && elapsed_ms !== null && elapsed_ms > 50
      ? (received_bytes * 1000) / elapsed_ms
      : null;
  const tokens =
    request.total_tokens ??
    (input_tokens !== null && output_tokens !== null
      ? input_tokens + output_tokens
      : null);
  return {
    ...request,
    active: "active" in request && request.active,
    recorded,
    speed,
    tokens,
  };
}

// Attempt IDs already include the retry suffix. A request ID may recur in
// another day's database, so the start time is part of the join.
export function requestFeed(
  live: LiveSnapshot | null | undefined,
  recorded: RecordedRequest[],
) {
  const remaining = new Set(recorded);
  const rows: FeedRow[] = [];
  for (const request of live?.requests ?? []) {
    const match = recorded.find(
      (r) =>
        r.request_id === request.request_id &&
        r.started_at_ms === request.started_at_ms &&
        remaining.has(r),
    );
    if (match) remaining.delete(match);
    rows.push(feedRow(request, match));
  }
  for (const r of remaining) rows.push(feedRow(r, r));
  rows.sort(
    (a, b) =>
      Number(b.active) - Number(a.active) || b.started_at_ms - a.started_at_ms,
  );
  const active = rows.filter((row) => row.active);
  const recent = rows.slice(active.length, active.length + 50);
  const visible = [...active, ...recent];
  const rates = active.flatMap((r) => r.speed ?? []);
  const times = recent.flatMap((r) => r.elapsed_ms ?? []).sort((a, b) => a - b);
  const middle = Math.floor(times.length / 2);
  const median = times.length
    ? (times[middle] + times[Math.floor((times.length - 1) / 2)]) / 2
    : null;
  const tokens = visible.flatMap((r) => r.tokens ?? []);
  return {
    rows: visible,
    in_flight: live ? Math.max(live.in_flight, active.length) : null,
    speed: rates.length ? rates.reduce((sum, rate) => sum + rate, 0) : null,
    median,
    tokens: tokens.length ? tokens.reduce((sum, n) => sum + n, 0) : null,
    token_reports: tokens.length,
    errors: visible.filter((r) => r.failed).length,
    active: active.length,
    max_speed: Math.max(0, ...visible.map((r) => r.speed ?? 0)),
  };
}

export type FeedFilter = "all" | "active" | "errors";

export function filterRequests(
  rows: FeedRow[],
  filter: FeedFilter,
  query: string,
) {
  const text = query.trim().toLowerCase();
  return rows.filter((row) => {
    if (filter === "active" && !row.active) return false;
    if (filter === "errors" && !row.failed) return false;
    return (
      !text ||
      [
        row.request_id,
        row.model,
        row.endpoint,
        row.account_id,
        row.provider_id,
        row.status,
      ].some((value) => value?.toString().toLowerCase().includes(text))
    );
  });
}
