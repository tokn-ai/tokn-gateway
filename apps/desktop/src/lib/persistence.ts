import { formatDuration } from "../inspect/format";

// A short queue is expected during a burst. Warn when an event has waited
// across several Live polls, even if it's the only one left.
export function delayedWriteAge(age_ms: number | null | undefined) {
  if (age_ms == null || age_ms < 5_000) return;
  return formatDuration(0, age_ms);
}
