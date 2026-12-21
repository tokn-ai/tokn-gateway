import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
} from "react";
import { api } from "../../lib/tauri";
import { OperationSummary } from "./OperationSummary";
import type { OperationResults } from "./trends";

type Props = Omit<
  ComponentProps<typeof OperationSummary>,
  "operation" | "breakdowns" | "onRetry"
> & { active: boolean };

// Both cards use the same day file. Read one day at a time, newest first,
// and reuse the result across range changes until the report is refreshed.
export function OperationSummaries({ active, ...props }: Props) {
  const { rows, calendar_only } = props;
  const [breakdowns, setBreakdowns] = useState<OperationResults>({});
  const reading = useRef(false);
  const days = useMemo(
    () =>
      rows
        .concat(calendar_only)
        .filter((row) => row.operation_cursor)
        .sort((a, b) => b.day.localeCompare(a.day)),
    [rows, calendar_only],
  );
  useEffect(() => {
    if (!active || reading.current) return;
    const next = days.find((row) => breakdowns[row.day] === undefined);
    if (!next?.operation_cursor) return;
    reading.current = true;
    const { day, operation_cursor } = next;
    void api
      .operationBreakdown(day, operation_cursor)
      .catch(() => null)
      .then((result) => {
        reading.current = false;
        setBreakdowns((previous) => ({ ...previous, [day]: result }));
      });
  }, [active, days, breakdowns]);

  function retry() {
    setBreakdowns((current) =>
      Object.fromEntries(
        Object.entries(current).filter(([, value]) => value !== null),
      ),
    );
  }

  return (
    <>
      {(["approval", "web"] as const).map((operation) => (
        <OperationSummary
          key={operation}
          operation={operation}
          breakdowns={breakdowns}
          onRetry={retry}
          {...props}
        />
      ))}
    </>
  );
}
