import { Globe, Shield } from "lucide-react";
import { useMemo } from "react";
import { formatMilliseconds } from "../../inspect/format";
import type { TrendDay } from "../../lib/types";
import { InvestigateButton } from "./InvestigateButton";
import type { InvestigationPeriod } from "./investigation-calendar";
import { operationActivity, type OpenDay, type TrendOperation } from "./trends";

const operations = {
  approval: {
    label: "Approval requests",
    icon: Shield,
    description: "Automated reviews of proposed actions",
  },
  web: {
    label: "Web requests",
    icon: Globe,
    description:
      "Queries, page opens, link clicks and finds, counted once per request",
  },
};

export function OperationSummary({
  operation,
  rows,
  calendar_only,
  period,
  status,
  onOpenDay,
}: {
  operation: TrendOperation;
  rows: TrendDay[];
  calendar_only: TrendDay[];
  period: InvestigationPeriod;
  status: string;
  onOpenDay: OpenDay;
}) {
  const { label, icon: Icon, description } = operations[operation];
  const totals = useMemo(
    () => operationActivity(operation, rows, calendar_only),
    [operation, rows, calendar_only],
  );
  return (
    <section className="trend-card" aria-label={label}>
      <header className="trend-card-heading">
        <h2 title={description}>
          <Icon size={16} aria-hidden="true" /> {label}
        </h2>
        <span>
          {totals.requests || !status ? (
            <>
              {totals.requests.toLocaleString()}{" "}
              {totals.requests === 1 ? "request" : "requests"}
              {status && " · Partial"}
            </>
          ) : (
            "—"
          )}
        </span>
      </header>
      {totals.requests ? (
        <dl className="trend-measures">
          <div>
            <dt title="Request errors and non-2xx HTTP responses">Failed</dt>
            <dd className={totals.failed ? "trend-failures" : undefined}>
              {totals.failed.toLocaleString()}
            </dd>
          </div>
          <div>
            <dt>Median latency</dt>
            <dd>{formatMilliseconds(totals.median_ms)}</dd>
          </div>
          <div>
            <dt title="95th percentile">P95 latency</dt>
            <dd>{formatMilliseconds(totals.p95_ms)}</dd>
          </div>
        </dl>
      ) : (
        <p className="trend-empty">
          {status || `No ${operation} requests in this period.`}
        </p>
      )}
      <div className="trend-operation-actions">
        <span>
          {totals.active_days > 0 &&
            `${totals.active_days} active ${totals.active_days === 1 ? "day" : "days"}`}
          {totals.total_tokens != null &&
            ` · ${totals.total_tokens.toLocaleString()} tokens`}
        </span>
        <InvestigateButton
          label={label}
          period={period}
          matches={totals.days}
          describe={({ requests, failed, total_tokens, median_ms }) => ({
            requests,
            detail: [
              `${failed.toLocaleString()} failed`,
              median_ms != null && `${formatMilliseconds(median_ms)} median`,
              total_tokens != null && `${total_tokens.toLocaleString()} tokens`,
            ]
              .filter(Boolean)
              .join(" · "),
          })}
          onOpen={(day) => onOpenDay(day, { operation })}
        />
      </div>
    </section>
  );
}
