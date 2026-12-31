import type { AccountProbe, UsageSummary } from "../../lib/types";

export function usageByAccount(rows: UsageSummary[]) {
  const totals = new Map<string, { requests: number; tokens: number }>();
  for (const row of rows) {
    if (row.account == null) continue;
    const entry = totals.get(row.account) ?? { requests: 0, tokens: 0 };
    entry.requests += row.requests;
    // Cache reads are already included in input tokens.
    entry.tokens += row.input_tokens + row.output_tokens;
    totals.set(row.account, entry);
  }
  return totals;
}

export function usedPercent(bucket: AccountProbe["secondary"][number]) {
  if (bucket.percent_used != null) return bucket.percent_used;
  if (bucket.total != null && bucket.total > 0 && bucket.used != null)
    return (bucket.used / bucket.total) * 100;
}

export type QuotaCheck = { provider: string } & (
  { probe: AccountProbe; error?: never } | { probe?: never; error: string }
);

export function quotaWarning({ probe }: QuotaCheck) {
  if (!probe) return "Check failed";
  if (probe.authentication === "failed") return "Authentication failed";
  if (probe.quota_status === "unavailable") return "Quota unavailable";
}

interface QuotaLine {
  label: string;
  value: string;
  percent?: number;
}

export function quotaLines(probe: AccountProbe) {
  const lines: QuotaLine[] = [];
  if (probe.metered) {
    const { label, entitlement, remaining } = probe.metered;
    lines.push({
      label: label.replaceAll("_", " "),
      value:
        entitlement == null
          ? "Unlimited"
          : entitlement > 0
            ? `${remaining.toLocaleString()} / ${entitlement.toLocaleString()} left`
            : `${remaining.toLocaleString()} left`,
    });
  }
  for (const bucket of probe.secondary) {
    const percent = usedPercent(bucket);
    lines.push({
      label: bucket.label.replace(/ usage$/, ""),
      value:
        percent != null
          ? `${Number(percent.toFixed(1))}% used`
          : bucket.used != null
            ? `${bucket.used.toLocaleString()} used`
            : "Not reported",
      percent,
    });
  }
  if (probe.credits != null)
    lines.push({ label: "Credits", value: probe.credits });
  return lines;
}
