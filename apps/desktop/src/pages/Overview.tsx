import { useEffect, useMemo, useState } from "react";
import { CalendarDays, Database, RefreshCw } from "lucide-react";
import { formatBytes } from "../lib/format";
import { api } from "../lib/tauri";
import type { StorageSummary } from "../lib/types";
import { useResource } from "../lib/useResource";
import { RequestHistory } from "./overview/RequestHistory";
import { ImageSummary } from "./overview/ImageSummary";
import { ModelUsage } from "./overview/ModelUsage";
import { OperationSummary } from "./overview/OperationSummary";
import { calendarStart } from "./overview/investigation-calendar";
import { TranscriptionSummary } from "./overview/TranscriptionSummary";
import {
  activityPeriod,
  dayInPeriod,
  earlierDay,
  type OpenDay,
  type TrendMetric,
  type TrendRange,
} from "./overview/trends";
import { useTrendData } from "./overview/useTrendData";
import "./overview.css";

const periods = [7, 30, 365] as const;
const date = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});
const utcToday = () => new Date().toISOString().slice(0, 10);

interface Props {
  active: boolean;
  onOpenDay: OpenDay;
}

export function Overview({ active, onOpenDay }: Props) {
  const [today, setToday] = useState(utcToday);
  const [range, setRange] = useState<TrendRange>(30);
  const [metric, setMetric] = useState<TrendMetric>("requests");
  const [selection, setSelection] = useState("");
  const [revision, setRevision] = useState(0);
  const day = dayInPeriod(selection, today, range);

  useEffect(() => {
    if (!active) return;
    setToday(utcToday());
    const interval = window.setInterval(() => setToday(utcToday()), 30_000);
    return () => window.clearInterval(interval);
  }, [active]);

  return (
    <div className="overview-page">
      <header className="page-heading">
        <div className="trend-title">
          <h1>Trends</h1>
          <span>
            <CalendarDays size={14} aria-hidden="true" />
            {date.formatRange(
              new Date(earlierDay(today, range - 1)),
              new Date(today),
            )}{" "}
            UTC
          </span>
        </div>
        <div className="trend-actions">
          <div
            role="group"
            aria-label="Reporting period"
            className="trend-period"
          >
            {periods.map((period) => (
              <button
                type="button"
                key={period}
                aria-pressed={range === period}
                onClick={() => {
                  setRange(period);
                  if (dayInPeriod(day, today, period) !== day) setSelection("");
                }}
              >
                {period} days
              </button>
            ))}
          </div>
          <button
            type="button"
            onClick={() => {
              setToday(utcToday());
              setRevision((value) => value + 1);
            }}
          >
            <RefreshCw size={14} aria-hidden="true" />
            Refresh
          </button>
        </div>
      </header>
      <Report
        key={today + ":" + revision}
        active={active}
        metric={metric}
        onMetric={setMetric}
        today={today}
        range={range}
        day={day}
        onSelect={setSelection}
        onOpenDay={onOpenDay}
      />
    </div>
  );
}

function Report({
  active,
  metric,
  onMetric,
  today,
  range,
  day,
  onSelect,
  onOpenDay,
}: Props & {
  metric: TrendMetric;
  onMetric: (metric: TrendMetric) => void;
  today: string;
  range: TrendRange;
  day: string;
  onSelect: (day: string) => void;
}) {
  const storage = useResource(api.storageSummary);
  const {
    rows,
    error,
    loading,
    missing,
    retry,
    calendar_only,
    onPickerChange,
    calendar_pending,
    calendar_retry,
  } = useTrendData(today, range, active);
  const period = useMemo(
    () => activityPeriod(rows, storage.data, today, range),
    [rows, storage.data, today, range],
  );
  const calendar_rows = useMemo(
    () => rows.concat(calendar_only),
    [rows, calendar_only],
  );
  const investigation = {
    start: calendarStart(period.days[0].day, today),
    end: today,
    selected: day,
    saved_days:
      storage.data && new Set(storage.data.days.map((entry) => entry.day)),
    loaded_days: new Set(calendar_rows.map((entry) => entry.day)),
    onPickerChange,
    pending: calendar_pending,
    retry: calendar_retry,
  };
  const status = loading
    ? `Loaded ${rows.length} of ${range} days`
    : error
      ? `Incomplete usage · ${rows.length} of ${range} days loaded`
      : missing
        ? "No usage database found"
        : "";
  return (
    <>
      <RequestHistory
        period={period}
        metric={metric}
        onMetric={onMetric}
        day={day}
        onSelect={onSelect}
        onOpenDay={onOpenDay}
        status={status}
        error={error}
        retry={retry}
      />
      <div className="trend-operations">
        <ImageSummary
          rows={calendar_rows}
          today={today}
          range={range}
          status={status}
          period={investigation}
          onOpenDay={onOpenDay}
        />
        <TranscriptionSummary
          active={active}
          today={today}
          range={range}
          period={investigation}
          storage={storage.data}
          storage_error={storage.error}
          onOpenDay={onOpenDay}
        />
        {(["approval", "web"] as const).map((operation) => (
          <OperationSummary
            key={operation}
            operation={operation}
            rows={rows}
            calendar_only={calendar_only}
            status={status}
            period={investigation}
            onOpenDay={onOpenDay}
          />
        ))}
      </div>
      <ModelUsage
        rows={rows}
        calendar_only={calendar_only}
        period={investigation}
        onOpenDay={onOpenDay}
        totals={period.totals}
        status={status}
      />
      <footer className="trend-storage">
        {storage.error ? (
          <div role="alert" className="trend-retry">
            <span>Database sizes unavailable. {storage.error}</span>
            <button
              type="button"
              disabled={storage.loading}
              onClick={() => void storage.refresh()}
            >
              Retry
            </button>
          </div>
        ) : storage.data ? (
          <DatabaseSizes storage={storage.data} />
        ) : (
          <span role="status">Reading database sizes…</span>
        )}
      </footer>
    </>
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
