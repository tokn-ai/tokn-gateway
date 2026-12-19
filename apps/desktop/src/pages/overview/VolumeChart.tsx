import { useMemo, useRef, type KeyboardEvent, type MouseEvent } from "react";
import { number } from "../../components/Feedback";
import { formatBytes } from "../../lib/format";
import { ActivityCalendar } from "./ActivityCalendar";
import {
  activity_day_count,
  activityDayForKey,
  axisTicks,
  chartValues,
  type ActivityDays,
} from "./activity-calendar";
import type { TrendMetric } from "./trends";
import "./chart.css";

const date = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const full_date = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeZone: "UTC",
});
const weekday = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  timeZone: "UTC",
});
const labels = {
  requests: "Requests",
  total_tokens: "Tokens",
  db_size: "Request DB size",
};

function detail(metric: TrendMetric, value?: number) {
  if (value == null) return "No data";
  if (metric === "db_size") return formatBytes(value);
  const unit = metric === "requests" ? "request" : "token";
  return `${value.toLocaleString()} ${unit}${value === 1 ? "" : "s"}`;
}

export function VolumeChart({
  days,
  selected_day,
  onSelect,
  metric,
}: {
  days: ActivityDays;
  selected_day: string;
  onSelect: (day: string) => void;
  metric: TrendMetric;
}) {
  const buttons = useRef<Array<HTMLButtonElement | null>>([]);
  const values = useMemo(() => chartValues(days, metric), [days, metric]);
  const range = days.length;
  if (!range) return null;
  const today = days[range - 1].day;
  const calendar = range === activity_day_count;
  const selected = days.some(({ day }) => day === selected_day)
    ? selected_day
    : today;

  function dayProps(index: number) {
    const { day, value } = values[index];
    const stamp = new Date(day);
    return {
      type: "button" as const,
      "aria-label": `${(calendar ? full_date : date).format(stamp)} UTC · ${detail(metric, value)}`,
      "aria-pressed": selected === day,
      "data-align":
        index < range * 0.2
          ? "start"
          : index >= range * 0.8
            ? "end"
            : undefined,
      tabIndex: selected === day ? 0 : -1,
      onClick(event: MouseEvent<HTMLButtonElement>) {
        onSelect(day);
        event.currentTarget.focus({ preventScroll: true });
      },
      ref: (button: HTMLButtonElement | null) => {
        buttons.current[index] = button;
      },
      onKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
        if (event.altKey || event.ctrlKey || event.metaKey) return;
        const next = activityDayForKey(
          index,
          range,
          event.key,
          calendar ? stamp.getUTCDay() : undefined,
        );
        if (next == null) return;
        event.preventDefault();
        if (next === index) return;
        onSelect(days[next].day);
        buttons.current[next]?.focus();
      },
    };
  }

  const bytes = metric === "db_size";
  const axis = bytes ? formatBytes : number;
  const ticks = axisTicks(
    Math.max(...values.map(({ value }) => value ?? 0)),
    bytes,
  );

  return (
    <div
      className="volume-chart"
      role="group"
      aria-label={`${labels[metric]} by UTC day`}
      aria-describedby="volume-chart-keys"
    >
      <p className="sr-only" id="volume-chart-keys">
        Use the arrow keys to select a date. Home and End select the first and
        last date.
      </p>
      {calendar ? (
        <ActivityCalendar
          values={values}
          dayProps={dayProps}
          show_streaks={metric === "requests"}
        />
      ) : (
        <div className="trend-chart">
          <div className="trend-axis" aria-hidden="true">
            {ticks.map((tick) => (
              <span key={tick}>{tick ? axis(tick) : "0"}</span>
            ))}
          </div>
          <div className="trend-guides" aria-hidden="true">
            {ticks.map((tick) => (
              <span key={tick} />
            ))}
          </div>
          <div className="trend-plot" data-days={range}>
            {values.map(({ day, value }, index) => (
              <button key={day} className="trend-point" {...dayProps(index)}>
                {value == null ? (
                  <span className="trend-gap" />
                ) : (
                  <span
                    className={value === 0 ? "trend-zero" : "trend-bar"}
                    style={{ height: `${(100 * value) / ticks[0]}%` }}
                  />
                )}
                {(range === 7 || index % 5 === 0 || day === today) && (
                  <time dateTime={day}>
                    {day === today
                      ? "Today"
                      : (range === 7 ? weekday : date).format(new Date(day))}
                  </time>
                )}
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
