import { useState } from "react";
import { ArrowUpRight, Boxes, ChevronDown } from "lucide-react";
import { number } from "../../components/Feedback";
import type { TrendDay } from "../../lib/types";
import { modelUsage, type activityPeriod, type OpenDay } from "./trends";

const preview = 5;
const columns = [
  ["input_tokens", "Input"],
  ["cached_tokens", "Cached"],
  ["output_tokens", "Output"],
  ["total_tokens", "Total tokens"],
] as const;
const date = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});

export function ModelUsage({
  rows,
  day,
  onOpenDay,
  totals,
  status,
}: {
  rows: TrendDay[];
  day: string;
  onOpenDay: OpenDay;
  totals: ReturnType<typeof activityPeriod>["totals"];
  status: string;
}) {
  const [expanded, setExpanded] = useState(false);
  const models = modelUsage(rows, day);
  const visible = expanded ? models : models.slice(0, preview);
  const total = totals.requests;
  return (
    <section className="trend-card trend-models" aria-label="Model usage">
      <header className="trend-card-heading">
        <h2>
          <Boxes size={16} aria-hidden="true" />
          Model usage
        </h2>
        {models.length > 0 && (
          <span>
            {models.length} {models.length === 1 ? "model" : "models"}
            {status && " · Partial"}
          </span>
        )}
      </header>
      {!models.length ? (
        <p className="trend-empty">
          {status || "No model requests in this period."}
        </p>
      ) : (
        <>
          <table aria-label="Usage by model">
            <thead>
              <tr>
                <th scope="col">Model</th>
                <th scope="col">Requests</th>
                {columns.map(([key, label]) => (
                  <th scope="col" key={key}>
                    {label}
                  </th>
                ))}
                <th
                  scope="col"
                  title="Open the selected day if the model was active, otherwise its most recent day in this period"
                >
                  Investigate
                </th>
              </tr>
            </thead>
            <tbody>
              {visible.map((row) => {
                const share = total ? (100 * row.requests) / total : 0;
                const title = `Investigate ${row.model} on ${row.log_day} UTC`;
                return (
                  <tr key={row.model}>
                    <th scope="row">
                      <span title={row.model}>{row.model}</span>
                      <small title={row.providers.join(", ")}>
                        {row.providers.join(", ")}
                      </small>
                    </th>
                    <td>
                      <div className="trend-share">
                        {row.requests.toLocaleString()}
                        <span>
                          {share > 0 && share < 1 ? "<1" : Math.round(share)}%
                        </span>
                      </div>
                      <div className="trend-model-bar" aria-hidden="true">
                        <span style={{ width: `${share}%` }} />
                      </div>
                    </td>
                    {columns.map(([key]) => (
                      <td key={key} title={row[key]?.toLocaleString()}>
                        {row[key] == null ? "—" : number(row[key])}
                      </td>
                    ))}
                    <td>
                      <button
                        type="button"
                        title={title}
                        aria-label={title}
                        onClick={() => onOpenDay(row.log_day, false, row.model)}
                      >
                        {date.format(new Date(row.log_day))}
                        <ArrowUpRight size={13} aria-hidden="true" />
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
            <tfoot>
              <tr>
                <th scope="row">All models</th>
                <td>{total?.toLocaleString() ?? "—"}</td>
                {columns.map(([key]) => (
                  <td key={key} title={totals[key]?.toLocaleString()}>
                    {totals[key] == null ? "—" : number(totals[key])}
                  </td>
                ))}
                <td />
              </tr>
            </tfoot>
          </table>
          {models.length > preview && (
            <button
              className="trend-expand"
              type="button"
              aria-expanded={expanded}
              onClick={() => setExpanded(!expanded)}
            >
              {expanded ? "Show fewer" : `Show all ${models.length} models`}
              <ChevronDown size={14} aria-hidden="true" />
            </button>
          )}
        </>
      )}
    </section>
  );
}
