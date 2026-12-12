import { useMemo, useState } from "react";
import { LoaderCircle } from "lucide-react";
import type { DailyActivity } from "../../lib/types";
import { ErrorMessage, number } from "../../components/Feedback";
import { ActivityCalendar } from "./ActivityCalendar";
import { activity_day_count, buildActivityCalendar } from "./activity-calendar";

const periods = [7, 30, activity_day_count] as const;
const weekday = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  timeZone: "UTC",
});
const date = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeZone: "UTC",
});
const short_date = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  timeZone: "UTC",
});

interface HistoryProps {
  rows?: DailyActivity[];
  error: string;
  onOpenDay: (day: string) => void;
}

export function RequestHistory({ rows, error, onOpenDay }: HistoryProps) {
  const [range, setRange] = useState<number>(7);
  const [preview, setPreview] = useState<string>();
  const today = new Date().toISOString().slice(0, 10);
  const days = useMemo(
    () => buildActivityCalendar(rows ?? [], new Date(today)).days.slice(-range),
    [rows, today, range],
  );
  const peak = Math.max(...days.map((day) => day.requests));
  const total = days.reduce((sum, day) => sum + day.requests, 0);
  const current = days.find((day) => day.day === preview);
  const is_week = range === 7;
  return (
    <section className="request-history" aria-labelledby="history-title">
      <header className="overview-section-heading">
        <div>
          <h2 id="history-title">Requests by day</h2>
          <p className="usage-period">
            {rows && (
              <>
                {total.toLocaleString()} {total === 1 ? "attempt" : "attempts"}{" "}
                ·{" "}
              </>
            )}
            Last {range} days · UTC
          </p>
        </div>
        <div className="usage-range" role="group" aria-label="Activity period">
          {periods.map((period) => (
            <button
              key={period}
              type="button"
              aria-pressed={range === period}
              onClick={() => {
                setRange(period);
                setPreview(undefined);
              }}
            >
              {period} days
            </button>
          ))}
        </div>
      </header>
      {error && (
        <ErrorMessage
          error={rows ? "Showing previously loaded activity. " + error : error}
        />
      )}
      {!rows ? (
        <div className="activity-state" role="status">
          {error ? (
            "Request activity is unavailable."
          ) : (
            <>
              <LoaderCircle size={18} className="overview-spinning" />
              Loading activity…
            </>
          )}
        </div>
      ) : range === activity_day_count ? (
        <ActivityCalendar rows={rows} onOpenDay={onOpenDay} />
      ) : !total ? (
        <div className="activity-state" role="status">
          No model requests recorded in the last {range} days.
        </div>
      ) : (
        <div
          className="request-bars"
          onMouseLeave={() => setPreview(undefined)}
        >
          {days.map(({ day, requests }, index) => {
            const stamp = new Date(day);
            const label = `${date.format(stamp)} · ${requests.toLocaleString()} ${requests === 1 ? "attempt" : "attempts"}`;
            return (
              <button
                className="request-bar"
                type="button"
                key={day}
                aria-label={requests ? `Open activity for ${label}` : label}
                disabled={!requests}
                onMouseEnter={() => setPreview(day)}
                onFocus={() => setPreview(day)}
                onBlur={() => setPreview(undefined)}
                onClick={() => onOpenDay(day)}
                title={label}
              >
                {is_week && <span>{number(requests)}</span>}
                <span className="bar-track">
                  <span style={{ height: `${(100 * requests) / peak}%` }} />
                </span>
                <time dateTime={day}>
                  {is_week
                    ? index === 6
                      ? "Today"
                      : weekday.format(stamp)
                    : short_date.format(stamp)}
                </time>
              </button>
            );
          })}
        </div>
      )}
      {rows && total > 0 && range !== activity_day_count && (
        <p className="chart-caption">
          {current
            ? `${date.format(new Date(current.day))} · ${current.requests.toLocaleString()} ${current.requests === 1 ? "attempt" : "attempts"}`
            : "Select a day to inspect its requests."}
        </p>
      )}
    </section>
  );
}
