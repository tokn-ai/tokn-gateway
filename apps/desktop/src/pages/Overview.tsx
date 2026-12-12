import { useState } from "react";
import { ArrowRight, ChevronDown, LoaderCircle, RefreshCw } from "lucide-react";
import { ErrorMessage, number } from "../components/Feedback";
import { api } from "../lib/tauri";
import { summarizeUsage } from "../lib/usage";
import { useResource } from "../lib/useResource";
import { RequestHistory } from "./overview/RequestHistory";
import "./overview.css";

const usage_metrics = [
  { key: "requests", label: "Requests" },
  { key: "input_tokens", label: "Input tokens" },
  { key: "output_tokens", label: "Output tokens" },
  { key: "cached_tokens", label: "Cached tokens" },
] as const;

const model_preview_count = 5;

export function Overview({
  onNavigate,
  onOpenDay,
}: {
  onNavigate: (page: "inspect") => void;
  onOpenDay: (day: string) => void;
}) {
  const activity = useResource(api.dailyActivity);
  const usage = useResource(api.usage);
  const [show_all_models, setShowAllModels] = useState(false);
  const refreshing = activity.loading || usage.loading;
  const { totals, models } = summarizeUsage(usage.data ?? []);
  const visible_models = show_all_models
    ? models
    : models.slice(0, model_preview_count);
  const usage_loading = usage.loading && !usage.data;
  const usage_unavailable = !usage.data && Boolean(usage.error);

  return (
    <div className="overview-page">
      <section aria-labelledby="usage-title">
        <header className="page-heading">
          <div>
            <h1 id="usage-title">Usage</h1>
            <p className="usage-period">
              Requests and tokens in the last 24 hours
            </p>
          </div>
          <div className="actions">
            <button
              className="overview-activity"
              type="button"
              onClick={() => onNavigate("inspect")}
            >
              View activity <ArrowRight size={15} aria-hidden="true" />
            </button>
            <button
              className="overview-refresh"
              type="button"
              onClick={() => {
                void activity.refresh();
                void usage.refresh();
              }}
              disabled={refreshing}
            >
              <RefreshCw
                size={14}
                aria-hidden="true"
                className={refreshing ? "overview-spinning" : ""}
              />
              {refreshing ? "Refreshing…" : "Refresh"}
            </button>
          </div>
        </header>
        {usage.error && (
          <ErrorMessage
            error={`${usage.data ? "Showing previously loaded usage. " : ""}${usage.error}`}
          />
        )}
        <dl className="usage-stats" aria-busy={usage_loading}>
          {usage_metrics.map(({ key, label }) => (
            <div className="usage-stat" key={key}>
              <dt>{label}</dt>
              <dd title={usage.data ? totals[key].toLocaleString() : undefined}>
                {usage_loading ? (
                  <span className="usage-loading-value" aria-hidden="true" />
                ) : usage_unavailable ? (
                  <span aria-label="Unavailable">—</span>
                ) : (
                  number(totals[key])
                )}
              </dd>
            </div>
          ))}
        </dl>
      </section>
      <RequestHistory
        rows={activity.data}
        error={activity.error}
        onOpenDay={onOpenDay}
      />
      <section aria-labelledby="models-title">
        <div className="usage-models">
          <div className="usage-models-heading">
            <h2 id="models-title">Usage by model</h2>
            <span>Last 24 hours</span>
          </div>
          {usage_loading ? (
            <div className="usage-placeholder" role="status">
              <LoaderCircle
                size={19}
                className="overview-spinning"
                aria-hidden="true"
              />
              <span>Loading usage…</span>
            </div>
          ) : usage_unavailable ? (
            <div className="usage-placeholder">
              <p>Model usage is unavailable.</p>
              <button type="button" onClick={() => void usage.refresh()}>
                Try again
              </button>
            </div>
          ) : !models.length ? (
            <div className="usage-placeholder">
              <strong>No model usage yet</strong>
              <p>Send a request through the gateway to see model usage here.</p>
            </div>
          ) : (
            <>
              <div
                className="usage-table-scroll"
                role="region"
                aria-label="Model usage"
                tabIndex={0}
              >
                <table className="usage-model-table">
                  <caption className="sr-only">
                    Model usage recorded in the last 24 hours
                  </caption>
                  <thead>
                    <tr>
                      <th scope="col">Model</th>
                      <th scope="col" aria-sort="descending">
                        Requests
                      </th>
                      <th scope="col">Input tokens</th>
                      <th scope="col">Output tokens</th>
                      <th scope="col">Cached tokens</th>
                    </tr>
                  </thead>
                  <tbody>
                    {visible_models.map((row) => (
                      <tr key={row.model}>
                        <th scope="row">
                          <span className="usage-model-name" title={row.model}>
                            {row.model || "Unknown model"}
                          </span>
                          {row.providers.length > 0 && (
                            <span
                              className="usage-model-provider"
                              title={row.providers.join(" · ")}
                            >
                              {row.providers.join(" · ")}
                            </span>
                          )}
                        </th>
                        <td title={row.requests.toLocaleString()}>
                          <div className="usage-request-count">
                            <span
                              className="usage-request-bar"
                              aria-hidden="true"
                            >
                              <span
                                style={{
                                  width: `${totals.requests ? (row.requests / totals.requests) * 100 : 0}%`,
                                }}
                              />
                            </span>
                            <span>{number(row.requests)}</span>
                          </div>
                        </td>
                        <td title={row.input_tokens.toLocaleString()}>
                          {number(row.input_tokens)}
                        </td>
                        <td title={row.output_tokens.toLocaleString()}>
                          {number(row.output_tokens)}
                        </td>
                        <td title={row.cached_tokens.toLocaleString()}>
                          {number(row.cached_tokens)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {models.length > model_preview_count && (
                <div className="usage-models-footer">
                  <button
                    type="button"
                    onClick={() => setShowAllModels(!show_all_models)}
                    aria-expanded={show_all_models}
                  >
                    {show_all_models
                      ? "Show fewer models"
                      : `Show all ${models.length} models`}
                    <ChevronDown size={14} aria-hidden="true" />
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      </section>
    </div>
  );
}
