import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, Mic } from "lucide-react";
import { formatMilliseconds } from "../../inspect/format";
import { TRANSCRIPTION_PATH } from "../../lib/llm-endpoint";
import { api } from "../../lib/tauri";
import type { TranscriptionActivity } from "../../lib/types";
import { earlierDay, transcriptionTotals } from "./trends";

interface Props {
  today: string;
  range: 0 | 7 | 30;
  day: string;
  onSelect: (day: string) => void;
  onOpen: (day: string, path: string) => void;
}

// Each read opens at most one archive. Start with the newest days and
// reuse completed or pending reads when the selected period changes.
function useTranscriptions(today: string, range: number) {
  const reads = useRef(new Map<string, Promise<TranscriptionActivity>>());
  const [results, setResults] = useState<
    Record<string, TranscriptionActivity | null>
  >({});
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      for (let offset = 0; offset < range; offset++) {
        const date = earlierDay(today, offset);
        let pending = reads.current.get(date);
        if (!pending) {
          pending = api.transcriptionActivity(date);
          reads.current.set(date, pending);
        }
        const result = await pending.catch(() => null);
        if (cancelled) return;
        if (!result) reads.current.delete(date);
        setResults((prev) =>
          prev[date] === result ? prev : { ...prev, [date]: result },
        );
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [today, range, retry]);

  const days = Array.from({ length: range }, (_, i) => earlierDay(today, i));
  const pending = days.filter((date) => results[date] === undefined).length;
  const errors = days.filter((date) => results[date] === null);
  const rows = days.flatMap((date) => results[date] ?? []);
  const active = days.filter((date) => results[date]?.latency_ms.length);
  return {
    totals: transcriptionTotals(rows),
    active,
    pending,
    errors,
    retry: () => {
      setResults((current) =>
        Object.fromEntries(Object.entries(current).filter(([, v]) => v)),
      );
      setRetry((n) => n + 1);
    },
  };
}

export function TranscriptionSummary({
  today,
  range,
  day,
  onSelect,
  onOpen,
}: Props) {
  const { totals, active, pending, errors, retry } = useTranscriptions(
    today,
    range,
  );
  if (!range) return null;
  const selected = active.includes(day) ? day : active[0];
  return (
    <section
      className="trend-media trend-transcriptions"
      aria-label="Transcription activity"
    >
      <div>
        <h3>
          <Mic size={16} aria-hidden="true" /> Transcriptions
          <span>
            {totals.requests.toLocaleString()} · {range} days
          </span>
        </h3>
        {totals.requests > 0 && (
          <dl>
            <div>
              <dt>With text</dt>
              <dd>{totals.with_text.toLocaleString()}</dd>
            </div>
            <div>
              <dt>Empty</dt>
              <dd>{totals.empty.toLocaleString()}</dd>
            </div>
            {totals.unavailable > 0 && (
              <div>
                <dt>Unavailable</dt>
                <dd>{totals.unavailable.toLocaleString()}</dd>
              </div>
            )}
            {totals.failed > 0 && (
              <div>
                <dt>Failed</dt>
                <dd>{totals.failed.toLocaleString()}</dd>
              </div>
            )}
          </dl>
        )}
        {pending > 0 ? (
          <p role="status">
            Checking request history · {range - pending} of {range} days
          </p>
        ) : errors.length > 0 ? (
          <p role="alert" className="trend-incomplete">
            {errors.length} {errors.length === 1 ? "day" : "days"} unavailable
            <button type="button" onClick={retry}>
              Retry
            </button>
          </p>
        ) : null}
      </div>
      {totals.requests > 0 && (
        <dl className="trend-latencies">
          <div>
            <dt>Median latency</dt>
            <dd>{formatMilliseconds(totals.median_ms)}</dd>
          </div>
          <div>
            <dt title="95th percentile">P95 latency</dt>
            <dd>{formatMilliseconds(totals.p95_ms)}</dd>
          </div>
        </dl>
      )}
      {selected && (
        <div className="trend-recordings">
          <select
            aria-label="Transcription day in UTC"
            value={selected}
            onChange={(event) => onSelect(event.currentTarget.value)}
          >
            {active.map((value) => (
              <option value={value} key={value}>
                {value}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={() => onOpen(selected, TRANSCRIPTION_PATH)}
          >
            Investigate <ArrowUpRight size={13} aria-hidden="true" />
          </button>
        </div>
      )}
    </section>
  );
}
