import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { number } from "../../components/Feedback";
import { formatBytes } from "../../lib/format";
import type { DailyActivity, StorageSummary } from "../../lib/types";
import { activityPeriod } from "./trends";

const date = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const weekday = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  timeZone: "UTC",
});

const metrics = [
  {
    key: "requests",
    label: "Requests",
    empty: "No requests recorded for these dates.",
  },
  {
    key: "total_tokens",
    label: "Tokens",
    empty: "No tokens reported for these dates.",
  },
  {
    key: "db_size",
    label: "Request DB size",
    empty: "No request files on disk for these dates.",
  },
] as const;
type VolumeMetric = (typeof metrics)[number]["key"];

function valueLabel(metric: VolumeMetric, value?: number | null) {
  if (value == null) return "—";
  if (metric === "db_size") return formatBytes(value);
  return value >= 1_000_000 ? number(value) : value.toLocaleString();
}

function metricNote(
  metric: VolumeMetric,
  totals: ReturnType<typeof activityPeriod>["totals"],
) {
  if (metric === "requests") return "Recorded model attempts";
  if (metric === "db_size") return "Current size of daily files and archives";
  const counts = [
    [totals.input_tokens, "input"],
    [totals.output_tokens, "output"],
    [totals.cached_tokens, "cached"],
  ] as const;
  return (
    counts
      .flatMap(([value, name]) =>
        value == null ? [] : [`${number(value)} ${name}`],
      )
      .join(" · ") || "Reported tokens"
  );
}

export function VolumeChart({
  rows,
  storage,
  today,
  range,
  selected_day,
  onSelect,
}: {
  rows?: DailyActivity[];
  storage?: StorageSummary;
  today: string;
  range: 7 | 30;
  selected_day: string;
  onSelect: (day: string) => void;
}) {
  const [chosen, setChosen] = useState<VolumeMetric>("requests");
  const metric = rows ? chosen : "db_size";
  const [preview, setPreview] = useState<string>();
  const buttons = useRef<Array<HTMLButtonElement | null>>([]);
  const { days, totals } = useMemo(
    () => activityPeriod(rows, storage, today, range),
    [rows, storage, today, range],
  );
  const selected = days.find((item) => item.day === selected_day);
  const active = days.find((item) => item.day === preview) ?? selected;
  const maximum = Math.max(...days.map((day) => day[metric] ?? 0));
  const peak = Math.ceil(maximum / 2) * 2;
  const axis = metric === "db_size" ? formatBytes : number;
  const missing = days.filter((day) => day[metric] == null).length;

  function navigate(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const next = index + (event.key === "ArrowLeft" ? -1 : 1);
    if (!days[next]) return;
    onSelect(days[next].day);
    buttons.current[next]?.focus();
  }

  if (!rows && !storage) return null;

  return (
    <>
      <div className="trend-metrics" role="group" aria-label="Daily metric">
        {metrics.map(({ key, label }) => {
          const value = totals[key];
          return (
            <button
              type="button"
              key={key}
              disabled={key === "db_size" ? !storage : !rows}
              aria-pressed={metric === key}
              title={
                value == null
                  ? undefined
                  : `${value.toLocaleString()} ${key === "db_size" ? "bytes" : label.toLowerCase()}`
              }
              onClick={() => setChosen(key)}
            >
              {label}
              <strong>{valueLabel(key, value)}</strong>
            </button>
          );
        })}
      </div>
      <div className="trend-note">
        <span>
          {date.formatRange(new Date(days[0].day), new Date(today))} UTC
        </span>
        <span>{metricNote(metric, totals)}</span>
      </div>
      {!peak ? (
        <div className="activity-state" role="status">
          {metrics.find(({ key }) => key === metric)?.empty}
        </div>
      ) : (
        <>
          <div className="trend-chart">
            <div className="trend-axis" aria-hidden="true">
              <span>{axis(peak)}</span>
              <span>{axis(peak / 2)}</span>
              <span>0</span>
            </div>
            <div className="trend-plot" role="group" aria-label="Select a day">
              {days.map((entry, index) => {
                const { day } = entry;
                const value = entry[metric];
                const detail =
                  value == null
                    ? "No data"
                    : metric === "db_size"
                      ? formatBytes(value)
                      : `${value.toLocaleString()} ${metric === "requests" ? "requests" : "tokens"}`;
                const label = `${date.format(new Date(day))} UTC · ${detail}`;
                return (
                  <button
                    type="button"
                    key={day}
                    className="trend-point"
                    aria-pressed={selected_day === day}
                    aria-label={label}
                    title={label}
                    tabIndex={(selected?.day ?? today) === day ? 0 : -1}
                    onClick={() => onSelect(day)}
                    onMouseEnter={() => setPreview(day)}
                    onMouseLeave={() => setPreview(undefined)}
                    onFocus={() => setPreview(day)}
                    onBlur={() => setPreview(undefined)}
                    ref={(button) => {
                      buttons.current[index] = button;
                    }}
                    onKeyDown={(event) => navigate(event, index)}
                  >
                    {value == null ? (
                      <span className="trend-gap">–</span>
                    ) : (
                      value > 0 && (
                        <span
                          className="trend-bar"
                          style={{ height: `${(100 * value) / peak}%` }}
                        />
                      )
                    )}
                    {(range === 7 || index % 6 === 0 || day === today) && (
                      <time dateTime={day}>
                        {day === today
                          ? "Today"
                          : (range === 7 ? weekday : date).format(
                              new Date(day),
                            )}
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
                <time dateTime={active.day}>
                  {date.format(new Date(active.day))}
                </time>
                <span>{valueLabel("requests", active.requests)} requests</span>
                <span>
                  {valueLabel("total_tokens", active.total_tokens)} tokens
                </span>
                <span>{valueLabel("db_size", active.db_size)} on disk</span>
              </>
            ) : (
              "Select a day to check its log."
            )}
            {missing > 0 && (
              <span>
                {range - missing}/{range} days reported
              </span>
            )}
          </div>
        </>
      )}
    </>
  );
}
