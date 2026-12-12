import { useState } from "react";
import {
  ArrowLeft,
  ArrowUpRight,
  ChevronDown,
  LoaderCircle,
  RefreshCw,
} from "lucide-react";
import { ErrorMessage, number } from "../components/Feedback";
import { api } from "../lib/tauri";
import { summarizeUsage } from "../lib/usage";
import { useResource } from "../lib/useResource";
import { RequestHistory } from "./overview/RequestHistory";
import { earlierDay } from "./overview/trends";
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
  onOpenDay: (day: string, errors_only?: boolean, query?: string) => void;
}) {
  const activity = useResource(api.dailyActivity);
  const usage = useResource(api.usage);
  const [show_all_models, setShowAllModels] = useState(false);
  const [today, setToday] = useState(() =>
    new Date().toISOString().slice(0, 10),
  );
  const [search_previous, setSearchPrevious] = useState(false);
  const search_day = search_previous ? earlierDay(today, 1) : today;
  const refreshing = activity.loading || usage.loading;
  const { totals, models } = summarizeUsage(usage.data ?? []);
  const visible_models = show_all_models
    ? models
    : models.slice(0, model_preview_count);
  const usage_loading = usage.loading && !usage.data;
  const usage_unavailable = !usage.data && Boolean(usage.error);

  return (
    <div className="overview-page">
      <header className="page-heading">
        <h1>Trends</h1>
        <div className="actions">
          <button
            className="overview-activity"
            type="button"
            onClick={() => onNavigate("inspect")}
          >
            <ArrowLeft size={15} aria-hidden="true" /> Back to investigation
          </button>
          <button
            className="overview-refresh"
            type="button"
            onClick={() => {
              setToday(new Date().toISOString().slice(0, 10));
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
      <RequestHistory
        key={today}
        today={today}
        rows={activity.data}
        error={activity.error}
        onOpenDay={onOpenDay}
      />
      <section className="usage-report" aria-labelledby="usage-title">
        <header className="usage-report-heading">
          <h2 id="usage-title">Model usage</h2>
          <span>Last 24 hours</span>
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
        <div className="usage-models">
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
              <div className="usage-models-heading">
                <div className="usage-model-split" aria-hidden="true">
                  {models.map((row, index) => (
                    <span
                      key={row.model}
                      data-color={index % 5}
                      style={{ flexGrow: row.requests }}
                    />
                  ))}
                </div>
                <label>
                  Search model in
                  <select
                    value={search_day}
                    onChange={(event) =>
                      setSearchPrevious(event.currentTarget.value !== today)
                    }
                  >
                    <option value={today}>Today’s log · UTC</option>
                    <option value={earlierDay(today, 1)}>
                      Yesterday’s log · UTC
                    </option>
                  </select>
                </label>
              </div>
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
                        Requests · share
                      </th>
                      <th scope="col">Input tokens</th>
                      <th scope="col">Output tokens</th>
                      <th scope="col">Cached tokens</th>
                    </tr>
                  </thead>
                  <tbody>
                    {visible_models.map((row, index) => (
                      <tr key={row.model}>
                        <th scope="row">
                          <div className="usage-model-identity">
                            <span data-color={index % 5} aria-hidden="true" />
                            <div>
                              {row.model ? (
                                <button
                                  className="usage-model-name"
                                  type="button"
                                  title={`Search for ${row.model} on ${search_day} UTC`}
                                  aria-label={`Search for ${row.model} on ${search_day} UTC`}
                                  onClick={() =>
                                    onOpenDay(search_day, false, row.model)
                                  }
                                >
                                  <span>{row.model}</span>
                                  <ArrowUpRight size={13} aria-hidden="true" />
                                </button>
                              ) : (
                                "Unknown model"
                              )}
                              {row.providers.length > 0 && (
                                <span
                                  className="usage-model-provider"
                                  title={row.providers.join(" · ")}
                                >
                                  {row.providers.join(" · ")}
                                </span>
                              )}
                            </div>
                          </div>
                        </th>
                        <td title={row.requests.toLocaleString()}>
                          <div className="usage-request-count">
                            <span>{number(row.requests)}</span>
                            <span>
                              {totals.requests
                                ? (
                                    row.requests / totals.requests
                                  ).toLocaleString(undefined, {
                                    style: "percent",
                                    maximumFractionDigits: 1,
                                  })
                                : "—"}
                            </span>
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
