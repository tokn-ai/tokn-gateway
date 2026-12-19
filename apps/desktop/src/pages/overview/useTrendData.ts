import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../lib/tauri";
import type { TrendDay } from "../../lib/types";
import { trendBatches, type TrendRange } from "./trends";

type Batch = { rows: TrendDay[] } | { error: string };
type Results = Record<string, Batch>;

function batchState(
  batches: ReturnType<typeof trendBatches>,
  results: Results,
) {
  const rows: TrendDay[] = [];
  for (const batch of batches) {
    const result = results[batch.end_day];
    if (!result) return { rows, pending: batch };
    if ("error" in result)
      return { rows, failed: batch.end_day, error: result.error };
    if (!result.rows.length) return { rows, missing: true };
    rows.push(...result.rows);
  }
  return { rows };
}

export function useTrendData(
  today: string,
  range: TrendRange,
  active: boolean,
) {
  const [results, setResults] = useState<Results>({});
  const [picker_open, setPickerOpen] = useState(false);
  const reading = useRef(false);
  const { report, extra } = useMemo(() => {
    const batches = trendBatches(today, range);
    const older = trendBatches(today, range, true).slice(batches.length);
    return {
      report: batchState(batches, results),
      extra: batchState(older, results),
    };
  }, [today, range, results]);

  // Read earlier dates this month only when investigating. Keep their
  // progress and failures separate from the selected report.
  const pending =
    report.pending ??
    (picker_open && !report.missing && !report.failed
      ? extra.pending
      : undefined);
  useEffect(() => {
    if (!active || reading.current || !pending) return;
    reading.current = true;
    const { end_day, days } = pending;
    void api
      .trendsPeriod(end_day, days)
      .then(
        (rows): Batch => ({ rows }),
        (error): Batch => ({ error: String(error) }),
      )
      .then((batch) => {
        reading.current = false;
        setResults((previous) => ({ ...previous, [end_day]: batch }));
      });
  }, [active, pending]);

  function retry() {
    const failed = report.failed ?? extra.failed;
    if (!failed) return;
    setResults((current) => {
      const next = { ...current };
      delete next[failed];
      return next;
    });
  }

  return {
    rows: report.rows,
    missing: report.missing,
    retry,
    error: report.error ?? "",
    loading: Boolean(report.pending),
    calendar_only: extra.rows,
    onPickerChange: setPickerOpen,
    calendar_pending: Boolean(pending),
    calendar_retry: report.failed || extra.failed ? retry : undefined,
  };
}
