import { useEffect, useState } from "react";
import { api } from "../../lib/tauri";
import type { LiveSnapshot, RecordedRequest } from "../../lib/types";

interface Sample<T> {
  data?: T;
  updated?: number;
  error?: string;
}

// Wait for the last read to finish. Pausing, hiding the webview or leaving
// Live invalidates a pending response as well as stopping future reads.
function useSample<T>(
  enabled: boolean,
  read: () => Promise<T>,
  interval: number,
  retention: "keep" | "clear",
) {
  const [sample, setSample] = useState<Sample<T>>({});
  useEffect(() => {
    if (!enabled) {
      if (retention === "clear") setSample({});
      return;
    }
    let cancelled = false;
    let timer: number;
    async function refresh() {
      try {
        const data = await read();
        if (!cancelled) setSample({ data, updated: Date.now() });
      } catch (error) {
        if (!cancelled)
          setSample((prev) => ({
            ...(retention === "keep" ? prev : {}),
            error: String(error),
          }));
      }
      if (!cancelled) timer = window.setTimeout(refresh, interval);
    }
    void refresh();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [enabled, read, interval, retention]);
  return sample;
}

interface FeedSample {
  live: Sample<LiveSnapshot | null>;
  history: Sample<RecordedRequest[]>;
  state?: string;
}

export function useFeed(active: boolean, state?: string) {
  const [frozen, setFrozen] = useState<FeedSample | null>(null);
  const [hidden, setHidden] = useState(document.hidden);
  useEffect(() => {
    const change = () => setHidden(document.hidden);
    document.addEventListener("visibilitychange", change);
    return () => document.removeEventListener("visibilitychange", change);
  }, []);
  const enabled = active && !hidden && !frozen;
  const running = state === "running";
  const live = useSample(enabled && running, api.liveRequests, 1000, "clear");
  const snapshot = live.data;
  // While workers only report counts, recordings are the fastest way to see
  // new attempts. Changing the interval also refreshes when the burst ends.
  const missing_progress =
    snapshot && snapshot.in_flight > 0 && snapshot.reporting < snapshot.workers;
  const history = useSample(
    enabled,
    api.recentRequests,
    !running ? 15000 : missing_progress ? 1000 : 3000,
    "keep",
  );
  // Keep a frozen frame separate from the polling state. On resume we can
  // show saved rows immediately without presenting old progress as live.
  const current = { live, history, state };
  return {
    ...(frozen ?? current),
    paused: frozen !== null,
    togglePause: () => setFrozen(frozen ? null : current),
  };
}
