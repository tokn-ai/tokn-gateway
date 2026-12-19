import type { StorageSummary, TranscriptionActivity } from "../../lib/types";
import { earlierDay, transcriptionTotals, type TrendRange } from "./trends";

export function transcriptionDays(
  today: string,
  range: TrendRange,
  storage: StorageSummary | undefined,
  storage_error: string,
) {
  // Wait for the file list before probing individual days. If listing fails,
  // the single-day command can still open live and archived request files.
  if (!storage && !storage_error) return;
  const dates = storage && new Set(storage.days.map(({ day }) => day));
  return Array.from({ length: range }, (_, i) => earlierDay(today, i)).filter(
    (day) => !dates || dates.has(day),
  );
}

export type TranscriptionResults = Record<string, TranscriptionActivity | null>;

export function transcriptionPeriod(
  days: string[],
  results: TranscriptionResults,
) {
  const rows: TranscriptionActivity[] = [];
  const recordings = new Map<string, TranscriptionActivity>();
  const errors: string[] = [];
  for (const day of days) {
    const row = results[day];
    if (row === undefined) continue;
    if (row === null) {
      errors.push(day);
      continue;
    }
    rows.push(row);
    if (row.with_text || row.empty || row.unavailable || row.failed) {
      recordings.set(day, row);
    }
  }
  return {
    totals: transcriptionTotals(rows),
    recordings,
    errors,
    checked: rows.length + errors.length,
  };
}
