import { useEffect, useMemo, useRef, useState } from "react";
import { Mic } from "lucide-react";
import { formatMilliseconds } from "../../inspect/format";
import { TRANSCRIPTION_PATH } from "../../lib/llm-endpoint";
import { api } from "../../lib/tauri";
import type { StorageSummary } from "../../lib/types";
import {
  transcriptionDays,
  transcriptionPeriod,
  type TranscriptionResults,
} from "./transcription-period";
import type { TrendRange, OpenDay } from "./trends";
import { InvestigateButton } from "./InvestigateButton";
import type { InvestigationPeriod } from "./investigation-calendar";
import "./transcription.css";

interface Props {
  today: string;
  range: TrendRange;
  period: InvestigationPeriod;
  onOpenDay: OpenDay;
  active: boolean;
  storage?: StorageSummary;
  storage_error: string;
}

function useTranscriptions(days: string[] | undefined, active: boolean) {
  const [results, setResults] = useState<TranscriptionResults>({});
  const reading = useRef(false);

  // Schedule just one archive per render. Let a pending read finish and keep
  // its result, then check the latest period and visibility before continuing.
  useEffect(() => {
    if (!active || reading.current) return;
    const day = days?.find((date) => results[date] === undefined);
    if (!day) return;
    reading.current = true;
    void api
      .transcriptionActivity(day)
      .catch(() => null)
      .then((result) => {
        reading.current = false;
        setResults((current) => ({ ...current, [day]: result }));
      });
  }, [active, days, results]);

  const period = useMemo(
    () => transcriptionPeriod(days ?? [], results),
    [days, results],
  );
  function retry() {
    setResults((current) => {
      const next = { ...current };
      for (const date of period.errors) delete next[date];
      return next;
    });
  }
  return {
    ...period,
    retry,
    loaded_days: new Set(Object.keys(results).filter((day) => results[day])),
  };
}

export function TranscriptionSummary({
  today,
  range,
  period,
  onOpenDay,
  active,
  storage,
  storage_error,
}: Props) {
  const days = useMemo(
    () => transcriptionDays(today, range, storage, storage_error),
    [today, range, storage, storage_error],
  );
  const { totals, recordings, checked, errors, retry, loaded_days } =
    useTranscriptions(days, active);
  const loading = !days || checked < days.length;
  return (
    <section
      className="trend-card trend-transcriptions"
      aria-label="Transcription activity"
    >
      <header className="trend-card-heading">
        <h2>
          <Mic size={16} aria-hidden="true" /> Transcriptions
        </h2>
        {loading ? (
          <span role="status">
            {days && days.length > 1
              ? `Checked ${checked} of ${days.length} days`
              : "Loading history…"}
          </span>
        ) : errors.length > 0 && !totals.requests ? (
          <span>Incomplete</span>
        ) : (
          <span>
            {totals.requests.toLocaleString()}{" "}
            {totals.requests === 1 ? "request" : "requests"}
            {errors.length > 0 && " · Partial"}
          </span>
        )}
      </header>
      {recordings.size ? (
        <>
          <dl>
            <div>
              <dt>With text</dt>
              <dd>{totals.with_text.toLocaleString()}</dd>
            </div>
            <div>
              <dt>Empty</dt>
              <dd>{totals.empty.toLocaleString()}</dd>
            </div>
            <div>
              <dt>Median latency</dt>
              <dd>{formatMilliseconds(totals.median_ms)}</dd>
            </div>
            <div>
              <dt title="The saved response had no readable transcript">
                Unavailable
              </dt>
              <dd>{totals.unavailable.toLocaleString()}</dd>
            </div>
            <div>
              <dt>Failed</dt>
              <dd
                className={totals.failed ? "transcription-failures" : undefined}
              >
                {totals.failed.toLocaleString()}
              </dd>
            </div>
            <div>
              <dt title="95th percentile">P95 latency</dt>
              <dd>{formatMilliseconds(totals.p95_ms)}</dd>
            </div>
          </dl>
          <div className="trend-media-actions">
            <span>
              {recordings.size} active {recordings.size === 1 ? "day" : "days"}
            </span>
            <InvestigateButton
              label="Transcriptions"
              period={{
                ...period,
                loaded_days,
                saved_days: period.saved_days ?? loaded_days,
              }}
              matches={recordings}
              describe={({ with_text, empty, failed, unavailable }) => ({
                requests: with_text + empty + failed + unavailable,
                detail: [
                  `${with_text} with text`,
                  `${empty} empty`,
                  `${failed} failed`,
                  unavailable && `${unavailable} unavailable`,
                ]
                  .filter(Boolean)
                  .join(" · "),
              })}
              onOpen={(day) => onOpenDay(day, { url_path: TRANSCRIPTION_PATH })}
            />
          </div>
        </>
      ) : loading ? (
        <progress
          value={days ? checked : undefined}
          max={days?.length}
          aria-label="Checking request history"
        />
      ) : !errors.length ? (
        <p>No transcriptions in this period.</p>
      ) : null}
      {!loading && errors.length > 0 && (
        <div role="alert" className="transcription-incomplete">
          <span title={errors.join(", ")}>
            Couldn’t read {errors.length} {errors.length === 1 ? "day" : "days"}{" "}
            of history.
          </span>
          <button type="button" onClick={retry}>
            Retry
          </button>
        </div>
      )}
    </section>
  );
}
