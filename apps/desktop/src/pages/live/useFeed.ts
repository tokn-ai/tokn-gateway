import { useEffect, useState } from "react";
import { api } from "../../lib/tauri";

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
) {
  const [sample, setSample] = useState<Sample<T>>({});
  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    let timer: number;
    async function refresh() {
      try {
        const data = await read();
        if (!cancelled) setSample({ data, updated: Date.now() });
      } catch (error) {
        if (!cancelled)
          setSample((prev) => ({ ...prev, error: String(error) }));
      }
      if (!cancelled) timer = window.setTimeout(refresh, interval);
    }
    void refresh();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [enabled, read, interval]);
  return sample;
}

export function useFeed(active: boolean, running: boolean) {
  const [hidden, setHidden] = useState(document.hidden);
  useEffect(() => {
    const change = () => setHidden(document.hidden);
    document.addEventListener("visibilitychange", change);
    return () => document.removeEventListener("visibilitychange", change);
  }, []);
  const enabled = active && !hidden;
  const live = useSample(enabled && running, api.liveRequests, 1000);
  const history = useSample(
    enabled,
    api.recentRequests,
    running ? 3000 : 15000,
  );
  return { live, history };
}
