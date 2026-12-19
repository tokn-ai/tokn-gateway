import { useState } from "react";
import {
  ArrowUpRight,
  Database,
  Image as ImageIcon,
  LoaderCircle,
  ScanSearch,
} from "lucide-react";
import type {
  DailyActivity,
  RequestPage,
  StorageSummary,
} from "../../lib/types";
import { ErrorMessage } from "../../components/Feedback";
import { readInspector } from "../../inspect/api";
import { formatBytes } from "../../lib/format";
import { ActivityCalendar } from "./ActivityCalendar";
import { activity_day_count } from "./activity-calendar";
import { VolumeChart } from "./VolumeChart";
import { TranscriptionSummary } from "./TranscriptionSummary";
import { errorSample, earlierDay, imageActivity } from "./trends";

const periods = [7, 30, activity_day_count] as const;
const sample_limit = 100;

interface HistoryProps {
  refresh_id: number;
  rows?: DailyActivity[];
  storage?: StorageSummary;
  storage_error: string;
  today: string;
  error: string;
  onOpenDay: (
    day: string,
    errors_only?: boolean,
    query?: string,
    url_path?: string,
  ) => void;
}

export function RequestHistory({
  refresh_id,
  rows,
  storage,
  storage_error,
  today,
  error,
  onOpenDay,
}: HistoryProps) {
  const [range, setRange] = useState<(typeof periods)[number]>(7);
  const [day, setDay] = useState(today);
  const attempts = rows?.find((row) => row.day === day)?.requests;
  const images =
    rows && range !== activity_day_count
      ? imageActivity(rows, today, range)
      : undefined;
  return (
    <section className="request-history" aria-labelledby="history-title">
      <div className="trend-history-body">
        <header className="overview-section-heading">
          <h2 id="history-title">Daily activity</h2>
          <div
            className="usage-range"
            role="group"
            aria-label="Activity period"
          >
            {periods.map((period) => (
              <button
                key={period}
                type="button"
                aria-pressed={range === period}
                onClick={() => setRange(period)}
              >
                {period} days
              </button>
            ))}
          </div>
        </header>
        {error && (
          <ErrorMessage
            error={
              rows ? "Showing previously loaded activity. " + error : error
            }
          />
        )}
        {!rows && !error ? (
          <div className="activity-state" role="status">
            <LoaderCircle size={18} className="overview-spinning" />
            Loading activity…
          </div>
        ) : range === activity_day_count ? (
          rows && (
            <ActivityCalendar
              rows={rows}
              today={today}
              selected_day={day}
              onSelect={setDay}
            />
          )
        ) : (
          <VolumeChart
            rows={rows}
            storage={storage}
            today={today}
            range={range}
            selected_day={day}
            onSelect={setDay}
          />
        )}
      </div>
      <aside className="trend-log" aria-labelledby="trend-log-title">
        <header>
          <h2 id="trend-log-title">Errors</h2>
          <span>UTC</span>
        </header>
        <div className="trend-date">
          <input
            type="date"
            aria-label="Request log date in UTC"
            min={earlierDay(today, activity_day_count - 1)}
            max={today}
            value={day}
            onChange={(event) => {
              const value = event.currentTarget.value;
              if (value && event.currentTarget.validity.valid) setDay(value);
            }}
          />
          <button
            type="button"
            disabled={day === today}
            onClick={() => setDay(today)}
          >
            Today
          </button>
        </div>
        {attempts !== undefined && (
          <span className="trend-attempts">
            {attempts.toLocaleString()} recorded model{" "}
            {attempts === 1 ? "attempt" : "attempts"}
            {day === today ? " so far" : ""}
          </span>
        )}
        <LogSample key={day + "-" + attempts} day={day} />
        <div className="trend-log-links">
          <button type="button" onClick={() => onOpenDay(day)}>
            Open day <ArrowUpRight size={13} aria-hidden="true" />
          </button>
          <button type="button" onClick={() => onOpenDay(day, true)}>
            Open errors <ArrowUpRight size={13} aria-hidden="true" />
          </button>
        </div>
      </aside>
      {images && <ImageActivitySummary images={images} range={range} />}
      <TranscriptionSummary
        key={refresh_id}
        today={today}
        range={range === activity_day_count ? 0 : range}
        day={day}
        onSelect={setDay}
        onOpen={(value, path) => onOpenDay(value, false, undefined, path)}
      />
      <footer className="trend-storage">
        {storage_error && (
          <ErrorMessage
            error={`${storage ? "Showing previously loaded sizes. " : "Database sizes unavailable. "}${storage_error}`}
          />
        )}
        {storage ? (
          <DatabaseSizes storage={storage} />
        ) : (
          !storage_error && <span role="status">Reading database sizes…</span>
        )}
      </footer>
    </section>
  );
}

function ImageActivitySummary({
  images,
  range,
}: {
  images: NonNullable<ReturnType<typeof imageActivity>>;
  range: number;
}) {
  const operations = [
    ["Edit", images.edits],
    ["Generation", images.generations],
    ["Variation", images.variations],
    ["Understanding", images.understanding],
  ] as const;
  return (
    <section className="trend-media trend-images" aria-label="Image activity">
      <div>
        <h3>
          <ImageIcon size={16} aria-hidden="true" /> Image requests
          <span title="All reported tokens for these requests, including conversation context">
            {images.requests.toLocaleString()}
            {images.total_tokens != null &&
              ` · ${images.total_tokens.toLocaleString()} tokens`}
            {" · "}
            {range} days
          </span>
        </h3>
        <dl>
          {operations.map(
            ([label, count]) =>
              count > 0 && (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd>{count.toLocaleString()}</dd>
                </div>
              ),
          )}
        </dl>
        <p>
          {images.reports > 0
            ? `Token breakdown for ${images.reports.toLocaleString()} of ${images.requests.toLocaleString()} requests`
            : "No image and text token breakdown reported"}
          {images.recovered > 0 &&
            ` · ${images.recovered.toLocaleString()} recovered from saved responses`}
        </p>
      </div>
      <table aria-label="Reported tokens for image requests">
        <thead>
          <tr>
            <th scope="col">Tokens</th>
            <th scope="col">Input</th>
            <th scope="col">Output</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <th scope="row">Image</th>
            <td>{images.input_image?.toLocaleString() ?? "—"}</td>
            <td>{images.output_image?.toLocaleString() ?? "—"}</td>
          </tr>
          <tr>
            <th scope="row">Text</th>
            <td>{images.input_text?.toLocaleString() ?? "—"}</td>
            <td>{images.output_text?.toLocaleString() ?? "—"}</td>
          </tr>
        </tbody>
      </table>
    </section>
  );
}

function DatabaseSizes({ storage }: { storage: StorageSummary }) {
  const parts = [
    { label: "Request files", bytes: storage.request_bytes },
    { label: "Archives", bytes: storage.archive_bytes },
    { label: "Usage", bytes: storage.usage_bytes },
    { label: "Sessions", bytes: storage.sessions_bytes },
  ];
  const total = parts.reduce((sum, part) => sum + part.bytes, 0);
  return (
    <dl title="All dates, including database write-ahead logs and archives">
      <div>
        <dt>
          <Database size={14} aria-hidden="true" /> Total on disk · all dates
        </dt>
        <dd title={`${total.toLocaleString()} bytes`}>{formatBytes(total)}</dd>
      </div>
      {parts.map(({ label, bytes }) => (
        <div key={label}>
          <dt>{label}</dt>
          <dd title={`${bytes.toLocaleString()} bytes`}>
            {formatBytes(bytes)}
          </dd>
        </div>
      ))}
    </dl>
  );
}

// Usage attempts and request logs come from different stores. Always compute
// the failure rate from one bounded log read, never the usage count above it.
function LogSample({ day }: { day: string }) {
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
    <div className="trend-sample">
      <div role="status">
        {loading ? (
          "Reading request log…"
        ) : error ? (
          <ErrorMessage error={error} />
        ) : sample ? (
          sample.count ? (
            <>
              <strong>
                {((100 * sample.errors) / sample.count).toLocaleString(
                  undefined,
                  { maximumFractionDigits: 1 },
                )}
                % errors
              </strong>
              <span>
                {sample.errors} of {sample.partial ? "newest " : ""}
                {sample.count} log {sample.count === 1 ? "entry" : "entries"} ·{" "}
                {sample.http_429} with HTTP 429
              </span>
            </>
          ) : (
            "No request log entries for this date."
          )
        ) : (
          <>
            Check the newest {sample_limit} log entries for errors and HTTP 429
            responses.
          </>
        )}
      </div>
      <button type="button" disabled={loading} onClick={() => void analyze()}>
        <ScanSearch size={15} aria-hidden="true" />
        {sample ? "Check again" : error ? "Try again" : "Analyze errors"}
      </button>
    </div>
  );
}
