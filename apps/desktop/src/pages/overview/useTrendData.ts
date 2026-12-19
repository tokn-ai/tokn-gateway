import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../lib/tauri";
import type { TrendDay } from "../../lib/types";
import { trendBatches, type TrendRange } from "./trends";

type Batch = { rows: TrendDay[] } | { error: string };

export function useTrendData(
  today: string,
  range: TrendRange,
  active: boolean,
) {
  const [results, setResults] = useState<Record<string, Batch>>({});
  const reading = useRef(false);
  const batches = useMemo(() => trendBatches(today, range), [today, range]);
  const rows = useMemo(
    () =>
      batches.flatMap(({ end_day }) => {
        const batch = results[end_day];
        return batch && "rows" in batch ? batch.rows : [];
      }),
    [batches, results],
  );
  const pending = batches.find(({ end_day }) => !results[end_day]);
  const failed = batches.find(
    ({ end_day }) => results[end_day] && "error" in results[end_day],
  );
  const failure = failed && results[failed.end_day];
  const missing = batches.some(({ end_day }) => {
    const batch = results[end_day];
    return batch && "rows" in batch && !batch.rows.length;
  });

  useEffect(() => {
    if (!active || reading.current || missing || failed || !pending) return;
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
  }, [active, failed, missing, pending]);

  function retry() {
    if (!failed) return;
    setResults((current) => {
      const next = { ...current };
      delete next[failed.end_day];
      return next;
    });
  }

  return {
    rows,
    missing,
    retry,
    error: failure && "error" in failure ? failure.error : "",
    loading: Boolean(pending && !failed && !missing),
  };
}
