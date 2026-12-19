import { useState } from "react";
import { Boxes, ChevronDown } from "lucide-react";
import { InvestigateButton } from "./InvestigateButton";
import type { InvestigationPeriod } from "./investigation-calendar";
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

export function ModelUsage({
  rows,
  calendar_only,
  period,
  onOpenDay,
  totals,
  status,
}: {
  rows: TrendDay[];
  calendar_only: TrendDay[];
  period: InvestigationPeriod;
  onOpenDay: OpenDay;
  totals: ReturnType<typeof activityPeriod>["totals"];
  status: string;
}) {
  const [expanded, setExpanded] = useState(false);
  const models = modelUsage(rows, calendar_only);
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
                <th scope="col">History</th>
              </tr>
            </thead>
            <tbody>
              {visible.map((row) => {
                const share = total ? (100 * row.requests) / total : 0;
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
                      <InvestigateButton
                        label={row.model}
                        period={period}
                        matches={row.days}
                        describe={(model) => ({
                          requests: model.requests,
                          detail:
                            model.total_tokens == null
                              ? "No reported tokens"
                              : `${model.total_tokens.toLocaleString()} tokens`,
                        })}
                        onOpen={(day) => onOpenDay(day, { query: row.model })}
                      />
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
