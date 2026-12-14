import { useState } from "react";
import {
  Activity,
  ArrowDown,
  ArrowUp,
  ArrowDownToLine,
  ChevronRight,
  CircleAlert,
  Clock3,
  Layers3,
  Pause,
  Play,
  Search,
  Timer,
} from "lucide-react";
import { ErrorMessage, number } from "../components/Feedback";
import { formatMilliseconds, shortId } from "../inspect/format";
import { formatBytes } from "../lib/format";
import { useGateway } from "../lib/gateway";
import type { RecordedRequest } from "../lib/types";
import {
  filterRequests,
  requestFeed,
  type FeedRow,
  type FeedFilter,
} from "./live/requests";
import { useFeed } from "./live/useFeed";
import "./live.css";

interface LiveProps {
  active: boolean;
  onOpen: (request: RecordedRequest) => void;
  onGateway: () => void;
}

const clock = new Intl.DateTimeFormat(undefined, {
  hourCycle: "h23",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
});
const calendar = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
});
const speedLabel = (speed: number | null) =>
  speed === null ? "—" : formatBytes(speed) + "/s";
const countLabel = (count: number | null) =>
  count === null ? "—" : count.toLocaleString();

export function Live({ active, onOpen, onGateway }: LiveProps) {
  const { data: gateway, error: gateway_error } = useGateway();
  const [paused, setPaused] = useState(false);
  const [filter, setFilter] = useState<FeedFilter>("all");
  const [query, setQuery] = useState("");
  const running = gateway?.state === "running";
  const { live, history } = useFeed(active && !paused, running);
  const snapshot = running && !live.error ? live.data : null;
  const feed = requestFeed(snapshot, history.data ?? []);
  const rows = filterRequests(feed.rows, filter, query);
  const loading = !history.updated && !history.error && !feed.rows.length;
  const updated = Math.max(
    (running && live.updated) || 0,
    history.updated ?? 0,
  );
  const incomplete =
    running &&
    (snapshot === null ||
      (snapshot &&
        (!snapshot.workers || snapshot.reporting < snapshot.workers)));
  const filters = [
    ["all", "All", feed.rows.length],
    ["active", "In flight", feed.in_flight ?? "—"],
    ["errors", "Errors", feed.errors],
  ] as const;

  function sourceNotice() {
    if (gateway?.state === "stopped")
      return "Gateway stopped. Showing recorded requests.";
    if (!incomplete) return;
    if (live.error)
      return paused
        ? "Live connection unavailable."
        : "Live connection unavailable. Retrying…";
    if (snapshot?.reporting)
      return "Some workers only report counts. Recorded speeds are estimates.";
    if (snapshot?.workers)
      return "This gateway only reports in-flight counts. Recorded speeds use saved response sizes.";
    return "Live details unavailable. Showing recorded requests.";
  }

  function emptyMessage() {
    if (loading) return "Reading recent requests…";
    if (!query && filter === "active" && !feed.active && feed.in_flight)
      return "The gateway reports activity without request details.";
    if (query || filter !== "all") return "No matching requests";
    if (history.error) return "Waiting for request data…";
    return running ? "Waiting for the next request" : "No recent requests";
  }

  const notice = sourceNotice();
  return (
    <section className="live-page">
      <header className="live-heading">
        <h1>Live requests</h1>
        <span className="live-last-update">
          {paused ? "Paused" : updated ? "Updated" : "Connecting…"}{" "}
          {updated ? clock.format(updated) : ""}
        </span>
        <button
          type="button"
          disabled={!paused && !updated && !history.error}
          onClick={() => setPaused((value) => !value)}
        >
          {paused ? <Play size={14} /> : <Pause size={14} />}
          {paused ? "Resume" : "Pause"}
        </button>
      </header>

      <dl className="live-totals">
        <div>
          <dt>
            <Activity /> In flight
          </dt>
          <dd>
            {countLabel(gateway?.state === "stopped" ? 0 : feed.in_flight)}
          </dd>
        </div>
        <div title="Combined average receive speed of visible in-flight requests">
          <dt>
            <ArrowDownToLine /> Receiving
          </dt>
          <dd>{speedLabel(feed.speed)}</dd>
        </div>
        <div title="Median duration of recent requests with recorded timings">
          <dt>
            <Timer /> Median time
          </dt>
          <dd>{formatMilliseconds(feed.median ?? undefined)}</dd>
        </div>
        <div
          title={
            countLabel(feed.tokens) +
            " tokens reported across " +
            feed.token_reports +
            " requests"
          }
        >
          <dt>
            <Layers3 /> Reported tokens
          </dt>
          <dd>{feed.tokens === null ? "—" : number(feed.tokens)}</dd>
        </div>
        <div>
          <dt>
            <CircleAlert /> Errors
          </dt>
          <dd className={feed.errors ? "has-errors" : undefined}>
            {loading || (!feed.rows.length && history.error) ? (
              "—"
            ) : (
              <>
                {feed.errors} <small>of {feed.rows.length}</small>
              </>
            )}
          </dd>
        </div>
      </dl>

      {gateway_error && <ErrorMessage error={gateway_error} />}
      {history.error && (
        <ErrorMessage
          error={
            (history.updated
              ? "Showing earlier history. "
              : "Request history unavailable. ") + history.error
          }
        />
      )}
      {notice && (
        <div className="live-source">
          <span>{notice}</span>
          <button type="button" onClick={onGateway}>
            Gateway <ChevronRight size={13} />
          </button>
        </div>
      )}

      <div className="live-controls">
        <div role="group" aria-label="Filter requests">
          {filters.map(([id, label, count]) => (
            <button
              type="button"
              key={id}
              aria-pressed={filter === id}
              onClick={() => setFilter(id)}
            >
              {label} <span>{count}</span>
            </button>
          ))}
        </div>
        <label>
          <Search size={14} />
          <input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            aria-label="Search recent requests"
            placeholder="Search recent requests"
          />
        </label>
      </div>

      <div className="live-table">
        <div className="live-columns live-labels">
          <span>Started</span>
          <span>Model</span>
          <span>Provider</span>
          <span>Status</span>
          <span>Elapsed</span>
          <span>Transfer</span>
          <span title="Received bytes divided by elapsed time">Avg. speed</span>
          <span>Tokens</span>
        </div>
        <div className="live-list">
          {rows.map((row) => (
            <TrafficRow
              key={
                row.request_id +
                ":" +
                row.started_at_ms +
                ("row_id" in row ? ":" + row.row_id : "")
              }
              row={row}
              max_speed={feed.max_speed}
              onOpen={onOpen}
            />
          ))}
          {!rows.length && (
            <div className="live-empty" role="status">
              <Clock3 size={22} />
              {emptyMessage()}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}

function TrafficRow({
  row,
  max_speed,
  onOpen,
}: {
  row: FeedRow;
  max_speed: number;
  onOpen: LiveProps["onOpen"];
}) {
  const { recorded, active, failed, speed } = row;
  const pending = !active && row.elapsed_ms === null && !failed;
  const tone = active
    ? "active"
    : failed
      ? "error"
      : pending
        ? "pending"
        : "complete";
  const date = new Date(row.started_at_ms);
  const valid_date = Number.isFinite(date.getTime());
  const today = new Date().toDateString() === date.toDateString();
  const status = active
    ? row.received_bytes
      ? "Streaming"
      : "In flight"
    : failed && (row.status ?? 0) < 400
      ? "Failed"
      : (row.status ?? (pending ? "Recorded" : "Done"));
  const label = recorded ? "Open in Investigate" : "No saved request details";
  const content = (
    <>
      <span
        className="live-time"
        title={valid_date ? date.toLocaleString() : undefined}
      >
        {valid_date ? clock.format(date) : "—"}
        <small title={row.request_id}>
          {today || !valid_date
            ? shortId(row.request_id, 8)
            : calendar.format(date)}
        </small>
      </span>
      <span title={row.model ?? undefined}>
        <strong>{row.model || "—"}</strong>
        <small>{row.endpoint || "—"}</small>
      </span>
      <span
        title={[row.provider_id, row.account_id].filter(Boolean).join(" · ")}
      >
        <strong>{row.provider_id || "—"}</strong>
        <small>{row.account_id || "—"}</small>
      </span>
      <span className="live-status">
        <i />
        {status}
      </span>
      <span>{formatMilliseconds(row.elapsed_ms ?? undefined)}</span>
      <span className="live-transfer">
        <span title="Received">
          <ArrowDown />
          {row.received_bytes === null ? "—" : formatBytes(row.received_bytes)}
        </span>
        <small title="Sent">
          <ArrowUp />
          {row.sent_bytes === null ? "—" : formatBytes(row.sent_bytes)}
        </small>
      </span>
      <span
        className="live-rate"
        title={
          "row_id" in row
            ? "Estimated from recorded response size"
            : "Average receive speed"
        }
      >
        {speedLabel(speed)}
        {speed !== null && max_speed > 0 && (
          <span>
            <i style={{ width: (speed / max_speed) * 100 + "%" }} />
          </span>
        )}
      </span>
      <span
        title={[
          "Input " + countLabel(row.input_tokens),
          "Output " + countLabel(row.output_tokens),
          "Cached " + countLabel(row.cached_tokens),
        ].join(" · ")}
      >
        {countLabel(row.tokens)}
        <small>
          {row.output_tokens === null
            ? ""
            : countLabel(row.output_tokens) + " out"}
        </small>
      </span>
      {recorded && <ChevronRight size={14} />}
    </>
  );
  return recorded ? (
    <button
      className="live-columns live-row"
      data-tone={tone}
      type="button"
      onClick={() => onOpen(recorded)}
      title={label}
    >
      {content}
    </button>
  ) : (
    <div className="live-columns live-row" data-tone={tone} title={label}>
      {content}
    </div>
  );
}
