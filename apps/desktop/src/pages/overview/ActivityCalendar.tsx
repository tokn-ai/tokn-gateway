import { useMemo, type ComponentPropsWithRef, type CSSProperties } from "react";
import { buildActivityCalendar, type ActivityValue } from "./activity-calendar";

function daysLabel(count?: number) {
  if (count == null) return "—";
  return `${count} ${count === 1 ? "day" : "days"}`;
}

export function ActivityCalendar({
  values,
  dayProps,
  show_streaks,
}: {
  values: ActivityValue[];
  dayProps: (index: number) => ComponentPropsWithRef<"button">;
  show_streaks: boolean;
}) {
  const calendar = useMemo(() => buildActivityCalendar(values), [values]);
  return (
    <div className="activity-card">
      <div
        className="activity-calendar"
        style={{ "--activity-weeks": calendar.weeks } as CSSProperties}
      >
        <div className="activity-months" aria-hidden="true">
          {calendar.months.map(({ label, week }) => (
            <span
              key={week}
              style={{
                gridColumn: week + 1,
                justifySelf: calendar.weeks - week <= 2 ? "end" : undefined,
              }}
            >
              {label}
            </span>
          ))}
        </div>
        <div className="activity-weekdays" aria-hidden="true">
          <span>Mon</span>
          <span>Wed</span>
          <span>Fri</span>
        </div>
        <div className="activity-days">
          {calendar.days.map(({ day, level, week, weekday }, index) => (
            <button
              key={day}
              className="activity-day"
              {...dayProps(index)}
              data-level={level ?? "missing"}
              style={{ gridRow: weekday + 1, gridColumn: week + 1 }}
            />
          ))}
        </div>
      </div>
      <div className="activity-card-footer">
        {show_streaks && (
          <div className="activity-streaks">
            <span title="Consecutive active days ending today or yesterday">
              Current streak{" "}
              <strong>{daysLabel(calendar.current_streak)}</strong>
            </span>
            <span>
              Longest streak{" "}
              <strong>{daysLabel(calendar.longest_streak)}</strong>
            </span>
          </div>
        )}
        <div className="activity-legend" aria-hidden="true">
          {calendar.missing && (
            <>
              <span className="activity-legend-cell" data-level="missing" />{" "}
              <span>No data</span>
            </>
          )}
          <span>Less</span>
          {[0, 1, 2, 3, 4].map((level) => (
            <span
              className="activity-legend-cell"
              data-level={level}
              key={level}
            />
          ))}
          <span>More</span>
        </div>
      </div>
    </div>
  );
}
