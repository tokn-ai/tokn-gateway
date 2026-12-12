import { useId, useState } from "react";
import { number } from "../../components/Feedback";
import type { DailyActivity } from "../../lib/types";
import { comparePeriods } from "./trends";

const date = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const weekday = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  timeZone: "UTC",
});
const percent = new Intl.NumberFormat(undefined, {
  style: "percent",
  maximumFractionDigits: 1,
  signDisplay: "exceptZero",
});

type Days = ReturnType<typeof comparePeriods>["days"];
function line(days: Days, series: "requests" | "prior", peak: number) {
  return days
    .map((day, index) => {
      const value = day[series];
      if (value === undefined) return "";
      const command = days[index - 1]?.[series] === undefined ? "M" : "L";
      return `${command}${(1000 * (index + 0.5)) / days.length},${100 - (100 * value) / peak}`;
    })
    .join(" ");
}

export function VolumeChart({
  rows,
  today,
  range,
  selected_day,
  onSelect,
}: {
  rows: DailyActivity[];
  today: string;
  range: 7 | 30;
  selected_day: string;
  onSelect: (day: string) => void;
}) {
  const [preview, setPreview] = useState<string>();
  const gradient = useId();
  const { days, total, previous, change, covered } = comparePeriods(
    rows,
    today,
    range,
  );
  if (!covered)
    return (
      <div className="activity-state">
        No usage recorded for the last {range} complete UTC days.
      </div>
    );
  const active = days.find((item) => item.day === (preview ?? selected_day));
  const peak = Math.max(
    1,
    ...days.map((day) =>
      Math.max(
        day.requests ?? 0,
        previous === undefined ? 0 : (day.prior ?? 0),
      ),
    ),
  );
  const current = line(days, "requests", peak);
  const margin = 500 / days.length;
  const periodLabel = (key: "day" | "previous_day") =>
    date.formatRange(
      new Date(days[0][key]),
      new Date(days[days.length - 1][key]),
    );
  return (
    <>
      <div className="trend-tally">
        <strong>{total.toLocaleString()}</strong>
        <span>recorded {total === 1 ? "attempt" : "attempts"}</span>
        {change !== undefined && (
          <span className="trend-change">{percent.format(change)}</span>
        )}
        {previous !== undefined ? (
          <span>
            vs. {previous.toLocaleString()} in the prior {range} days
          </span>
        ) : (
          <span>
            {covered !== range
              ? `${covered} of ${range} days reported`
              : "Prior period unavailable"}
          </span>
        )}
      </div>
      <div className="trend-legend">
        <span>{periodLabel("day")}</span>
        {previous !== undefined && <span>{periodLabel("previous_day")}</span>}
        <small>Complete UTC days</small>
      </div>
      <div className="trend-chart">
        <div className="trend-axis" aria-hidden="true">
          <span>{number(peak)}</span>
          <span>{number(peak / 2)}</span>
          <span>0</span>
        </div>
        <div className="trend-plot">
          <svg
            aria-hidden="true"
            viewBox="0 0 1000 100"
            preserveAspectRatio="none"
          >
            <defs>
              <linearGradient id={gradient} x1="0" x2="0" y1="0" y2="1">
                <stop offset="0%" stopColor="currentColor" stopOpacity=".22" />
                <stop
                  offset="100%"
                  stopColor="currentColor"
                  stopOpacity=".015"
                />
              </linearGradient>
            </defs>
            {covered === range && (
              <path
                d={`${current} L${1000 - margin},100 L${margin},100 Z`}
                fill={`url(#${gradient})`}
              />
            )}
            {previous !== undefined && (
              <path
                className="trend-previous"
                d={line(days, "prior", peak)}
                fill="none"
                vectorEffect="non-scaling-stroke"
              />
            )}
            <path
              d={current}
              fill="none"
              stroke="currentColor"
              strokeWidth="2.5"
              strokeLinejoin="round"
              vectorEffect="non-scaling-stroke"
            />
          </svg>
          {days.map(({ day, requests }, index) => {
            const label = `${date.format(new Date(day))} · ${requests === undefined ? "No count recorded" : requests.toLocaleString() + (requests === 1 ? " attempt" : " attempts")}`;
            return (
              <button
                type="button"
                key={day}
                className="trend-point"
                aria-pressed={selected_day === day}
                aria-label={`Select ${label}`}
                title={label}
                onClick={() => onSelect(day)}
                onMouseEnter={() => setPreview(day)}
                onMouseLeave={() => setPreview(undefined)}
                onFocus={() => setPreview(day)}
                onBlur={() => setPreview(undefined)}
              >
                {requests !== undefined && (
                  <span style={{ bottom: `${(100 * requests) / peak}%` }} />
                )}
                {(range === 7 || index % 5 === 0 || index === range - 1) && (
                  <time dateTime={day}>
                    {range === 7
                      ? weekday.format(new Date(day))
                      : date.format(new Date(day))}
                  </time>
                )}
              </button>
            );
          })}
        </div>
      </div>
      <div className="chart-caption">
        {active ? (
          <>
            <span>
              {date.format(new Date(active.day))} ·{" "}
              {active.requests?.toLocaleString() ?? "No count"}
            </span>
            {previous !== undefined && (
              <span>
                {date.format(new Date(active.previous_day))} ·{" "}
                {active.prior?.toLocaleString()}
              </span>
            )}
          </>
        ) : (
          "Select a day to check its log."
        )}
      </div>
    </>
  );
}
