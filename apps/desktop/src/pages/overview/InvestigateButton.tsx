import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import { CalendarDays, ChevronLeft, ChevronRight } from "lucide-react";
import { Modal } from "../../components/Modal";
import {
  adjacentMonthDay,
  availableDates,
  calendarKeyDay,
  initialCalendarDay,
  monthDays,
  type InvestigationPeriod,
} from "./investigation-calendar";
import "./investigation-calendar.css";

interface Props<T> {
  label: string;
  period: InvestigationPeriod;
  matches: ReadonlyMap<string, T>;
  describe: (row: T) => { requests: number; detail: string };
  onOpen: (day: string) => void;
}

export function InvestigateButton<T>(props: Props<T>) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const { label, period, matches } = props;
  const dates = availableDates(period, matches);
  const unchecked =
    period.saved_days &&
    [...period.saved_days].some(
      (day) =>
        day >= period.start &&
        day <= period.end &&
        !period.loaded_days.has(day),
    );
  const disabled = !dates.length && !unchecked && !period.retry;
  const reason = period.saved_days
    ? "No matching saved requests"
    : "Request dates unavailable";
  return (
    <>
      <button
        type="button"
        className="trend-investigate"
        ref={trigger}
        aria-label={`Investigate ${label}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={disabled ? reason : `Choose a UTC date for ${label}`}
        disabled={disabled}
        onClick={(event) => {
          // WebKit doesn't focus buttons on mouse clicks. Give the dialog
          // a reliable focus target to return to on Escape.
          event.currentTarget.focus({ preventScroll: true });
          period.onPickerChange?.(true);
          setOpen(true);
        }}
      >
        <CalendarDays size={14} aria-hidden="true" /> Investigate
      </button>
      {open &&
        createPortal(
          <Calendar
            {...props}
            dates={dates}
            trigger={trigger}
            onClose={() => {
              period.onPickerChange?.(false);
              setOpen(false);
            }}
          />,
          document.body,
        )}
    </>
  );
}

const monthName = new Intl.DateTimeFormat(undefined, {
  month: "long",
  year: "numeric",
  timeZone: "UTC",
});
const dateName = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});
const weekday = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  timeZone: "UTC",
});
const weekdays = Array.from({ length: 7 }, (_, i) =>
  weekday.format(Date.UTC(2024, 0, 7 + i)),
);

function Calendar<T>({
  label,
  period,
  matches,
  describe,
  dates,
  trigger,
  onClose,
  onOpen,
}: Props<T> & {
  dates: string[];
  trigger: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
}) {
  // Follow arriving results until the user navigates. A chart selection in
  // an older month should never move the picker away from the current month.
  const [chosen, setCursor] = useState<string>();
  const cursor = chosen ?? initialCalendarDay(dates, period);
  const has_cursor = dates.includes(cursor);
  const [hover, setHover] = useState<string>();
  const focused = useRef<HTMLButtonElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const previous = adjacentMonthDay(dates, cursor, -1);
  const next =
    adjacentMonthDay(dates, cursor, 1) ??
    (cursor.slice(0, 7) < period.end.slice(0, 7) ? period.end : undefined);

  // Anchor the native modal to the button even when a table row is near a
  // window edge. The modal handles focus restoration, outside clicks and Esc.
  useLayoutEffect(() => {
    const dialog = grid.current?.closest("dialog");
    const button = trigger.current;
    if (!button || !dialog) return;
    const place = () => {
      const bounds = button.getBoundingClientRect();
      const { width, height } = dialog.getBoundingClientRect();
      const maxY = window.innerHeight - height - 12;
      let x = bounds.right - width;
      let y = bounds.bottom + 6;
      if (y > maxY) y = bounds.top - height - 6;
      if (y < 12) {
        // A short window might have room only beside the trigger.
        x =
          bounds.left > width + 18 ? bounds.left - width - 6 : bounds.right + 6;
        y = bounds.top + (bounds.height - height) / 2;
      }
      dialog.style.left =
        Math.max(12, Math.min(x, window.innerWidth - width - 12)) + "px";
      dialog.style.top = Math.max(12, Math.min(y, maxY)) + "px";
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [trigger]);

  useLayoutEffect(() => {
    if (has_cursor) focused.current?.focus({ preventScroll: true });
  }, [cursor, has_cursor]);

  function move(day: string) {
    setHover(undefined);
    setCursor(day);
  }
  function info(day: string) {
    const row = matches.get(day);
    const date = dateName.format(new Date(day));
    if (row && dates.includes(day)) {
      const { requests, detail } = describe(row);
      return {
        headline: `${date} · ${requests.toLocaleString()} ${requests === 1 ? "request" : "requests"}`,
        detail,
      };
    }
    const detail =
      day > period.end
        ? "Future date"
        : day < period.start
          ? "Outside the reporting period"
          : !period.saved_days?.has(day)
            ? "No saved request log"
            : !period.loaded_days.has(day)
              ? period.pending
                ? "Checking saved requests…"
                : "Daily details unavailable"
              : "No matching requests";
    return { headline: date, detail };
  }
  const preview =
    hover || has_cursor
      ? info(hover ?? cursor)
      : {
          headline: period.pending
            ? "Checking saved requests…"
            : period.retry
              ? "Some dates are unavailable"
              : "No matching requests this month",
          detail: previous
            ? "Use the previous month to see earlier dates."
            : "",
        };
  return (
    <Modal
      title={label}
      class_name="investigation-calendar"
      return_focus={trigger}
      onClose={onClose}
    >
      <div className="calendar-navigation">
        <button
          type="button"
          aria-label="Previous available month"
          disabled={!previous}
          onClick={() => previous && move(previous)}
        >
          <ChevronLeft size={16} aria-hidden="true" />
        </button>
        <strong aria-live="polite">
          {monthName.format(new Date(cursor))} <small>UTC</small>
        </strong>
        <button
          type="button"
          aria-label="Next available month"
          disabled={!next}
          onClick={() => next && move(next)}
        >
          <ChevronRight size={16} aria-hidden="true" />
        </button>
      </div>
      <div
        ref={grid}
        className="calendar-dates"
        role="group"
        aria-label="Choose a UTC date"
        onMouseLeave={() => setHover(undefined)}
      >
        {weekdays.map((name) => (
          <span key={name} aria-hidden="true">
            {name}
          </span>
        ))}
        {monthDays(cursor).map((day, index) => {
          if (!day) return <span key={index} />;
          const current = day === cursor;
          const disabled = !dates.includes(day);
          const { headline, detail } = info(day);
          return (
            <div
              key={day}
              onMouseEnter={() => setHover(day)}
              onMouseLeave={() => setHover(undefined)}
            >
              <button
                ref={current ? focused : undefined}
                type="button"
                data-day={day}
                disabled={disabled}
                aria-current={day === period.end ? "date" : undefined}
                aria-label={`${headline}. ${detail}`}
                tabIndex={current ? 0 : -1}
                onClick={() => {
                  onClose();
                  onOpen(day);
                }}
                onKeyDown={(event) => {
                  if (event.altKey || event.metaKey || event.ctrlKey) return;
                  const target = calendarKeyDay(dates, day, event.key);
                  if (!target) return;
                  event.preventDefault();
                  move(target);
                }}
              >
                {Number(day.slice(-2))}
              </button>
            </div>
          );
        })}
      </div>
      <div className="calendar-details">
        <strong>{preview.headline}</strong>
        <span>{preview.detail}</span>
        {period.pending && (hover || has_cursor) && (
          <span role="status">Checking more dates…</span>
        )}
        {period.retry && !period.pending && (
          <button type="button" onClick={period.retry}>
            Retry unavailable dates
          </button>
        )}
      </div>
    </Modal>
  );
}
