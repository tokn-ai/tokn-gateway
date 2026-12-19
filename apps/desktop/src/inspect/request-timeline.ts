import { recordedModel, requestKey, requestOutcome } from "./format";
import type { RequestSummary } from "./types";

interface Bucket {
  count: number;
  errors: number;
  target?: RequestSummary;
  selected: boolean;
}

export function investigationTarget(
  requests: readonly RequestSummary[],
): RequestSummary | undefined {
  return (
    requests.find((request) => requestOutcome(request).tone === "error") ??
    requests[0]
  );
}

// The inspector pages newest first. Plot just the loaded rows, oldest on the
// left, without implying anything about the rest of the UTC storage day.
export function requestTimeline(
  requests: readonly RequestSummary[],
  selected_key: string | undefined,
) {
  if (requests.length < 2) return;
  const first = requests[requests.length - 1].ts;
  const last = requests[0].ts;
  const span = last - first;
  if (span < 1_000) return;

  const buckets = Array.from(
    { length: Math.min(24, Math.floor(span / 1_000) + 1) },
    (): Bucket => ({ count: 0, errors: 0, selected: false }),
  );
  let errors = 0;
  let peak = 0;
  for (const request of requests) {
    const index = Math.floor(((request.ts - first) / span) * buckets.length);
    const bucket = buckets[Math.min(index, buckets.length - 1)];
    // Prefer the most recent error, falling back to the latest request.
    bucket.target ??= request;
    if (requestOutcome(request).tone === "error") {
      if (!bucket.errors) bucket.target = request;
      bucket.errors++;
      errors++;
    }
    bucket.count++;
    peak = Math.max(peak, bucket.count);
    bucket.selected ||= requestKey(request) === selected_key;
  }
  return { first, last, buckets, peak, errors };
}

export function loadedRequestSummary(requests: readonly RequestSummary[]) {
  const models = new Map<
    string | null,
    { count: number; latest: RequestSummary }
  >();
  let latest_error: RequestSummary | undefined;
  for (const request of requests) {
    if (!latest_error && requestOutcome(request).tone === "error") {
      latest_error = request;
    }
    const key = recordedModel(request.model) ?? null;
    const group = models.get(key);
    if (group) group.count++;
    else models.set(key, { count: 1, latest: request });
  }
  return {
    latest_error,
    models: [...models.values()].sort((a, b) => b.count - a.count),
  };
}
