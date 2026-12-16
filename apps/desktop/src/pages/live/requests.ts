import type {
  LiveSnapshot,
  RecordedRequest,
  RequestProgress,
} from "../../lib/types";

export type FeedRow = (RequestProgress | RecordedRequest) & {
  active: boolean;
  tone: "active" | "error" | "pending" | "complete";
  status_label: string;
  recorded?: RecordedRequest;
  speed: number | null;
  tokens: number | null;
};

function requestStatus(
  request: RequestProgress | RecordedRequest,
): Pick<FeedRow, "tone" | "status_label"> {
  if (request.failed)
    return {
      tone: "error",
      status_label:
        request.status && request.status >= 400
          ? String(request.status)
          : "Failed",
    };
  if ("active" in request && request.active)
    return {
      tone: "active",
      status_label: request.received_bytes ? "Streaming" : "In flight",
    };
  // A saved stream can already have an HTTP status before it finishes.
  if (request.elapsed_ms === null)
    return { tone: "pending", status_label: "Recorded" };
  return { tone: "complete", status_label: String(request.status ?? "Done") };
}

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
    ...requestStatus(request),
    active: "active" in request && request.active,
    recorded,
    speed,
    tokens,
  };
}

function median(values: number[]) {
  if (!values.length) return null;
  values.sort((a, b) => a - b);
  const middle = Math.floor(values.length / 2);
  return values.length % 2
    ? values[middle]
    : (values[middle - 1] + values[middle]) / 2;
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
  const tokens = visible.flatMap((r) => r.tokens ?? []);
  // The frontend counts request leases, while workers track attempts.
  // The two reads can straddle a completion, even with every worker reporting.
  return {
    rows: visible,
    in_flight: live?.in_flight ?? null,
    can_filter_active:
      active.length > 0 ||
      (live?.in_flight === 0 &&
        live.workers > 0 &&
        live.reporting === live.workers),
    speed: rates.length ? rates.reduce((sum, rate) => sum + rate, 0) : null,
    recent_speed: median(recent.flatMap((r) => r.speed ?? [])),
    median: median(recent.flatMap((r) => r.elapsed_ms ?? [])),
    tokens: tokens.length ? tokens.reduce((sum, n) => sum + n, 0) : null,
    token_reports: tokens.length,
    errors: visible.filter((r) => r.failed).length,
    active: active.length,
    max_speed: Math.max(0, ...visible.map((r) => r.speed ?? 0)),
  };
}

export type FeedFilter = "all" | "active" | "errors";

export function requestView(
  feed: ReturnType<typeof requestFeed>,
  filter: FeedFilter,
  query: string,
) {
  const text = query.trim().toLowerCase();
  const all = text
    ? feed.rows.filter((row) =>
        [
          row.request_id,
          row.model,
          row.endpoint,
          row.account_id,
          row.provider_id,
          row.status,
          row.status_label,
        ].some((value) => value?.toString().toLowerCase().includes(text)),
      )
    : feed.rows;
  const groups = {
    all,
    active: all.filter((row) => row.active),
    errors: all.filter((row) => row.failed),
  };
  // Preserve the user's choice across a temporary loss of worker progress.
  const selected =
    filter === "active" && !feed.can_filter_active ? "all" : filter;
  const filters = [
    { id: "all", label: feed.can_filter_active ? "All" : "Recent" },
    { id: "active", label: "In flight" },
    { id: "errors", label: "Errors" },
  ] as const;
  return {
    selected,
    rows: groups[selected],
    filters: filters
      .filter(({ id }) => id !== "active" || feed.can_filter_active)
      .map(({ id, label }) => ({ id, label, count: groups[id].length })),
  };
}
