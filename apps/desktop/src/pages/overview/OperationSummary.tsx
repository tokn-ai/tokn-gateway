import { Globe, Shield } from "lucide-react";
import { useMemo } from "react";
import { formatMilliseconds } from "../../inspect/format";
import type { TrendDay } from "../../lib/types";
import { InvestigateButton } from "./InvestigateButton";
import type { InvestigationPeriod } from "./investigation-calendar";
import {
  operationActivity,
  operationBreakdown,
  type OpenDay,
  type OperationResults,
  type TrendOperation,
} from "./trends";

const operations = {
  approval: {
    label: "Approval requests",
    icon: Shield,
    description: "Automated reviews of proposed actions",
    unknown: "Requests without a recorded decision",
  },
  web: {
    label: "Web requests",
    icon: Globe,
    description:
      "One request can contain multiple queries and fetches. Actions include failed attempts.",
    unknown: "Requests without a recorded web action",
  },
};

export function OperationSummary({
  operation,
  rows,
  calendar_only,
  breakdowns,
  onRetry,
  period,
  status,
  onOpenDay,
}: {
  operation: TrendOperation;
  rows: TrendDay[];
  calendar_only: TrendDay[];
  breakdowns: OperationResults;
  onRetry: () => void;
  period: InvestigationPeriod;
  status: string;
  onOpenDay: OpenDay;
}) {
  const { label, icon: Icon, description, unknown } = operations[operation];
  const totals = useMemo(
    () => operationActivity(operation, rows, calendar_only),
    [operation, rows, calendar_only],
  );
  const counts = operationBreakdown(operation, rows, breakdowns);
  const calendar_errors =
    counts.errors ||
    operationBreakdown(operation, calendar_only, breakdowns).errors;
  const approval = operation === "approval";
  const display = (count: number) =>
    counts.available ? count.toLocaleString() : "—";

  function retryDates() {
    period.retry?.();
    onRetry();
  }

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
              {(status || counts.pending > 0 || counts.errors > 0) &&
                " · Partial"}
            </>
          ) : (
            "—"
          )}
        </span>
      </header>
      {totals.requests ? (
        <dl className="trend-measures trend-operation-measures">
          <div>
            <dt
              title={
                approval
                  ? "Reviews allowing the action"
                  : "Individual searches, including batched queries"
              }
            >
              {approval ? "Accepted" : "Queries"}
            </dt>
            <dd>{display(approval ? counts.accepted : counts.queries)}</dd>
          </div>
          <div>
            <dt
              title={
                approval
                  ? "Reviews denying the action"
                  : "Page opens, link clicks and finds"
              }
            >
              {approval ? "Rejected" : "Fetches"}
            </dt>
            <dd>{display(approval ? counts.rejected : counts.fetches)}</dd>
          </div>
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
          {counts.unknown > 0 && (
            <div title={unknown}>
              <dt>Unknown</dt>
              <dd>{counts.unknown.toLocaleString()}</dd>
            </div>
          )}
        </dl>
      ) : (
        <p className="trend-empty">
          {status || `No ${operation} requests in this period.`}
        </p>
      )}
      {counts.pending > 0 && (
        <span role="status" className="trend-count-progress">
          Checking {approval ? "decisions" : "actions"} ·{" "}
          {counts.checked.toLocaleString()} of{" "}
          {totals.requests.toLocaleString()} requests checked
        </span>
      )}
      {counts.errors > 0 && (
        <div role="alert" className="trend-retry">
          Details unavailable for {counts.errors}{" "}
          {counts.errors === 1 ? "day" : "days"}.
          <button type="button" onClick={onRetry}>
            Retry
          </button>
        </div>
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
          period={calendar_errors ? { ...period, retry: retryDates } : period}
          matches={totals.days}
          describe={({ row, requests, failed, total_tokens, median_ms }) => {
            const day = operationBreakdown(operation, [row], breakdowns);
            const details = approval
              ? [
                  `${day.accepted.toLocaleString()} accepted`,
                  `${day.rejected.toLocaleString()} rejected`,
                ]
              : [
                  `${day.queries.toLocaleString()} ${day.queries === 1 ? "query" : "queries"}`,
                  `${day.fetches.toLocaleString()} ${day.fetches === 1 ? "fetch" : "fetches"}`,
                ];
            return {
              requests,
              detail: [
                ...(day.available ? details : []),
                `${failed.toLocaleString()} failed`,
                day.unknown && `${day.unknown.toLocaleString()} unknown`,
                day.pending && "Checking details…",
                day.errors && "Details unavailable",
                median_ms != null && `${formatMilliseconds(median_ms)} median`,
                total_tokens != null &&
                  `${total_tokens.toLocaleString()} tokens`,
              ]
                .filter(Boolean)
                .join(" · "),
            };
          }}
          onOpen={(day) => onOpenDay(day, { operation })}
        />
      </div>
    </section>
  );
}
