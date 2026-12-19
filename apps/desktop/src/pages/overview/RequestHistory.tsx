import { useState } from "react";
import { ArrowUpRight, ChartColumn, ScanSearch } from "lucide-react";
import { number } from "../../components/Feedback";
import { readInspector } from "../../inspect/api";
import { formatBytes } from "../../lib/format";
import type { RequestPage } from "../../lib/types";
import { VolumeChart } from "./VolumeChart";
import {
  type activityPeriod,
  errorSample,
  type OpenDay,
  type TrendMetric,
} from "./trends";

const metrics = [
  { key: "requests", label: "Model requests" },
  { key: "total_tokens", label: "Reported tokens" },
  { key: "db_size", label: "Request DB size" },
] as const;
const sample_limit = 100;
interface Props {
  period: ReturnType<typeof activityPeriod>;
  metric: TrendMetric;
  onMetric: (metric: TrendMetric) => void;
  day: string;
  onSelect: (day: string) => void;
  onOpenDay: OpenDay;
  status: string;
  error: string;
  retry: () => void;
}

export function RequestHistory({
  period: { days, totals },
  metric,
  onMetric,
  day,
  onSelect,
  onOpenDay,
  status,
  error,
  retry,
}: Props) {
  const selected = days.find((entry) => entry.day === day);
  const requests = selected?.requests;
  const tokens = requests === 0 ? 0 : selected?.total_tokens;
  const size = selected?.db_size;
  return (
    <section className="trend-card trend-history" aria-label="Daily activity">
      <header className="trend-card-heading">
        <h2>
          <ChartColumn size={16} aria-hidden="true" /> Daily activity
        </h2>
        <span role="status">
          {status ||
            (totals.requests === 0 ? "No model requests in this period" : "")}
        </span>
      </header>
      {error && (
        <div role="alert" className="trend-retry">
          <span>{error}</span>
          <button type="button" onClick={retry}>
            Retry
          </button>
        </div>
      )}
      <div
        className="trend-metrics"
        role="group"
        aria-label="Daily activity metric"
      >
        {metrics.map(({ key, label }) => {
          const value = totals[key];
          const bytes = key === "db_size";
          return (
            <button
              key={key}
              type="button"
              aria-label={label}
              aria-pressed={metric === key}
              onClick={() => onMetric(key)}
            >
              <span>{label}</span>
              <strong
                title={
                  value == null
                    ? "Unavailable"
                    : value.toLocaleString() + (bytes ? " bytes" : "")
                }
              >
                {value == null
                  ? "—"
                  : bytes
                    ? formatBytes(value)
                    : key === "requests"
                      ? value.toLocaleString()
                      : number(value)}
              </strong>
            </button>
          );
        })}
      </div>
      <VolumeChart
        days={days}
        metric={metric}
        selected_day={day}
        onSelect={onSelect}
      />
      <div className="trend-day">
        <input
          type="date"
          aria-label="Request log date in UTC"
          min={days[0].day}
          max={days.at(-1)?.day}
          value={day}
          onChange={(event) => {
            const { value, validity } = event.currentTarget;
            if (value && validity.valid) onSelect(value);
          }}
        />
        <div className="trend-day-values">
          <span>
            {requests?.toLocaleString() ?? "—"}{" "}
            {requests === 1 ? "request" : "requests"}
          </span>
          <span title={tokens?.toLocaleString()}>
            {tokens == null ? "—" : number(tokens)} tokens
          </span>
          <span>{size == null ? "—" : formatBytes(size)}</span>
        </div>
        <LogSample key={day} day={day} onOpenDay={onOpenDay} />
      </div>
    </section>
  );
}

// Log entries and usage attempts come from separate stores. Keep the error
// denominator scoped to the same bounded read as the failures.
function LogSample({ day, onOpenDay }: { day: string; onOpenDay: OpenDay }) {
  const [sample, setSample] = useState<ReturnType<typeof errorSample>>();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  async function analyze() {
    setLoading(true);
    setError("");
    try {
      const page = await readInspector<RequestPage>(
        `/api/requests?day=${day}&limit=${sample_limit}`,
      );
      setSample(errorSample(page));
    } catch (reason) {
      setSample(undefined);
      setError(String(reason));
    } finally {
      setLoading(false);
    }
  }
  return (
    <>
      <div className="trend-day-actions">
        <button
          type="button"
          disabled={loading}
          onClick={() => void analyze()}
          title={`Check the newest ${sample_limit} request log entries`}
        >
          <ScanSearch size={14} aria-hidden="true" />
          {loading
            ? "Checking…"
            : sample
              ? "Check again"
              : error
                ? "Retry"
                : "Analyze errors"}
        </button>
        <button
          type="button"
          onClick={() => onOpenDay(day, { errors_only: true })}
        >
          Open errors <ArrowUpRight size={13} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="primary"
          onClick={() => onOpenDay(day)}
        >
          Open day <ArrowUpRight size={13} aria-hidden="true" />
        </button>
      </div>
      {(error || sample) && (
        <div className="trend-sample" role="status">
          {error ||
            (sample?.count ? (
              <>
                <strong>
                  {((100 * sample.errors) / sample.count).toLocaleString(
                    undefined,
                    { maximumFractionDigits: 1 },
                  )}
                  % errors
                </strong>
                {" · "}
                {sample.errors} of {sample.partial ? "newest " : ""}
                {sample.count} log {sample.count === 1 ? "entry" : "entries"} ·{" "}
                {sample.http_429} with HTTP 429
              </>
            ) : (
              "No request log entries for this date."
            ))}
        </div>
      )}
    </>
  );
}
