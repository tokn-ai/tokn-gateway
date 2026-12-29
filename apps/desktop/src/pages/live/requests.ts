import {
  imageOperation,
  imageOperationLabel,
  isApprovalRequest,
  isLlmEndpoint,
  TRANSCRIPTION_PATH,
  WEB_PATH,
} from "../../lib/llm-endpoint";
import { imageLabels } from "../../lib/image-indicators";
import type {
  LiveSnapshot,
  RecordedRequest,
  RequestProgress,
} from "../../lib/types";

export const RECENT_WINDOW_MINUTES = 5;
const RECENT_WINDOW_MS = RECENT_WINDOW_MINUTES * 60_000;

export type FeedRow = (RequestProgress | RecordedRequest) & {
  active: boolean;
  tone: "active" | "error" | "pending" | "complete";
  status_label: string;
  recorded?: RecordedRequest;
  speed: number | null;
  tokens: number | null;
};

export function liveImageLabels(row: FeedRow) {
  return imageLabels(row, {
    operation: imageOperation(row.endpoint),
    compaction: modelIndicators(row).compaction,
  });
}

export function liveModelLabels(row: FeedRow): {
  title: string;
  subtitle: string;
  icon?: "approval" | "web" | "mic";
} {
  if (row.endpoint === "web") {
    const model = row.model?.trim();
    return {
      title: "Web",
      subtitle: model && model !== "unknown" ? model : "Query & fetch",
      icon: "web",
    };
  }
  if (row.model && isApprovalRequest(row.endpoint, row.model))
    return { title: "Approval", subtitle: row.model, icon: "approval" };
  if (row.endpoint === "transcription") {
    const model = row.model?.trim();
    const has_model = model && model !== "unknown";
    return {
      title: has_model ? model : "Transcription",
      subtitle: has_model ? "Transcription" : TRANSCRIPTION_PATH,
      icon: "mic",
    };
  }
  const image = imageOperation(row.endpoint);
  return {
    title: row.model || "—",
    subtitle: image ? imageOperationLabel(image) : row.endpoint || "—",
  };
}

// Older workers may omit both flags. Only borrow metadata from the exact
// saved attempt, and never infer the outbound tier from a compaction.
export function modelIndicators(row: FeedRow) {
  return {
    compaction:
      row.compaction ??
      row.recorded?.compaction ??
      (row.endpoint === "responses_compact" ||
        row.recorded?.endpoint === "responses_compact"),
    fast: row.priority ?? row.recorded?.priority ?? false,
  };
}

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

// Attempt IDs include retry suffixes but can recur across daily databases.
function attemptKey(row: RequestProgress | RecordedRequest) {
  return row.started_at_ms + ":" + row.request_id;
}

export function requestFeed(
  live: LiveSnapshot | null | undefined,
  recorded: RecordedRequest[],
  now_ms: number,
  llm_only = true,
) {
  const since_ms = now_ms - RECENT_WINDOW_MS;
  const recentStart = (ts: number) => ts >= since_ms && ts <= now_ms;
  // Index the live rows once. Large bursts can produce thousands of saved
  // attempts in five minutes, and a long stream can predate the window.
  const unmatched = new Map<string, FeedRow[]>();
  const attempts: FeedRow[] = [];
  let tracked = 0;
  for (const request of live?.requests ?? []) {
    if (!request.active && !recentStart(request.started_at_ms)) continue;
    const row = feedRow(request);
    const key = attemptKey(row);
    const matches = unmatched.get(key);
    if (matches) matches.push(row);
    else unmatched.set(key, [row]);
    attempts.push(row);
    if (row.active) tracked++;
  }
  for (const r of recorded) {
    const match = unmatched.get(attemptKey(r))?.pop();
    // A burst can drop a worker's completion event. Persistence writes
    // elapsed_ms only at completion, while a status can arrive mid-stream.
    if (match?.active && r.elapsed_ms !== null) {
      Object.assign(match, feedRow(r, r));
      tracked--;
      continue;
    }
    if (match) {
      match.recorded = r;
      match.model ??= r.model;
      match.active_image_input ??= r.active_image_input;
      match.image_input ??= r.image_input;
      // An older worker can omit the operation for a passthrough request.
      // Join before filtering so the saved label can identify that attempt.
      if (
        (!isLlmEndpoint(match.endpoint) && isLlmEndpoint(r.endpoint)) ||
        r.endpoint === "web" ||
        (!imageOperation(match.endpoint) && imageOperation(r.endpoint))
      )
        match.endpoint = r.endpoint;
      // A final usage report can be persisted after a worker's last snapshot.
      if (!match.active) {
        match.input_image_tokens ??= r.input_image_tokens;
        match.input_text_tokens ??= r.input_text_tokens;
        match.output_image_tokens ??= r.output_image_tokens;
        match.output_text_tokens ??= r.output_text_tokens;
        match.input_tokens ??= r.input_tokens;
        match.output_tokens ??= r.output_tokens;
        match.cached_tokens ??= r.cached_tokens;
        match.tokens ??=
          r.total_tokens ??
          (match.input_tokens !== null && match.output_tokens !== null
            ? match.input_tokens + match.output_tokens
            : null);
      }
    } else if (recentStart(r.started_at_ms)) attempts.push(feedRow(r, r));
  }
  const rows = attempts.filter(
    (row) =>
      (row.active || recentStart(row.started_at_ms)) &&
      (!llm_only || isLlmEndpoint(row.endpoint)),
  );
  rows.sort(
    (a, b) =>
      Number(b.active) - Number(a.active) || b.started_at_ms - a.started_at_ms,
  );
  const active = rows.filter((row) => row.active);
  const recent = rows.slice(active.length);
  const rates = active.flatMap((r) => r.speed ?? []);
  const tokens = rows.flatMap((r) => r.tokens ?? []);
  // Gateway totals include every kind of traffic. Never infer a model call
  // from a count-only worker, or treat a filtered-out row as a missing worker.
  const fully_reporting =
    live != null && live.workers > 0 && live.reporting === live.workers;
  const can_filter_active =
    tracked > 0 || (live?.in_flight === 0 && fully_reporting);
  const all_accounted_for =
    live?.in_flight === 0 || (fully_reporting && tracked >= live.in_flight);
  const llm_in_flight =
    active.length > 0 || all_accounted_for ? active.length : null;
  return {
    rows,
    tracked,
    in_flight: llm_only ? llm_in_flight : (live?.in_flight ?? null),
    can_filter_active,
    speed: rates.length ? rates.reduce((sum, rate) => sum + rate, 0) : null,
    recent_speed: median(recent.flatMap((r) => r.speed ?? [])),
    median: median(recent.flatMap((r) => r.elapsed_ms ?? [])),
    tokens: tokens.length ? tokens.reduce((sum, n) => sum + n, 0) : null,
    token_reports: tokens.length,
    errors: rows.filter((r) => r.failed).length,
    active: active.length,
    max_speed: rows.reduce((max, r) => Math.max(max, r.speed ?? 0), 0),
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
    ? feed.rows.filter((row) => {
        const { title, subtitle } = liveModelLabels(row);
        const images = liveImageLabels(row);
        return [
          row.request_id,
          row.model,
          row.endpoint,
          title,
          subtitle,
          images.input,
          images.input && "image input",
          images.generation,
          row.endpoint === "transcription" ? TRANSCRIPTION_PATH : undefined,
          row.endpoint === "web" ? `${WEB_PATH} query fetch` : undefined,
          row.account_id,
          row.provider_id,
          row.status,
          row.status_label,
        ].some((value) => value?.toString().toLowerCase().includes(text));
      })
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
