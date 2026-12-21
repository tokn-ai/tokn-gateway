import { useLayoutEffect, useRef, useState } from "react";
import {
  Activity,
  ArrowDown,
  ArrowUp,
  ArrowDownToLine,
  ChevronRight,
  CircleAlert,
  Clock3,
  Globe,
  ImageIcon,
  ImagePlus,
  Layers3,
  Mic,
  Pause,
  Play,
  Search,
  Shield,
  Timer,
  Zap,
} from "lucide-react";
import { ErrorMessage, number } from "../components/Feedback";
import { formatMilliseconds, shortId } from "../inspect/format";
import { formatBytes } from "../lib/format";
import { useGateway } from "../lib/gateway";
import { delayedWriteAge } from "../lib/persistence";
import type { RecordedRequest } from "../lib/types";
import {
  RECENT_WINDOW_MINUTES,
  liveImageLabels,
  liveModelLabels,
  modelIndicators,
  requestFeed,
  requestView,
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

function tokenLabel(
  direction: string,
  total: number | null,
  image?: number | null,
  text?: number | null,
) {
  const parts = [];
  if (image != null) parts.push(`${countLabel(image)} image`);
  if (text != null) parts.push(`${countLabel(text)} text`);
  const breakdown = parts.length ? ` (${parts.join(", ")})` : "";
  return `${direction} ${countLabel(total)}${breakdown}`;
}

const traffic_preference = "tokn.live.llm_only";
const operationIcons = {
  approval: Shield,
  web: Globe,
  mic: Mic,
};

function readLlmOnly() {
  try {
    return localStorage.getItem(traffic_preference) !== "false";
  } catch {
    return true;
  }
}

export function Live({ active, onOpen, onGateway }: LiveProps) {
  const { data: gateway, error: gateway_error } = useGateway();
  const [llm_only, setLlmOnly] = useState(readLlmOnly);
  const [filter, setFilter] = useState<FeedFilter>("all");
  const [query, setQuery] = useState("");
  const { live, history, state, now_ms, paused, togglePause } = useFeed(
    active,
    gateway?.state,
  );
  const running = state === "running";
  const stopped = state === "stopped";
  const snapshot = running ? live.data : undefined;
  const feed = requestFeed(snapshot, history.data ?? [], now_ms, llm_only);
  const { rows, filters, selected } = requestView(feed, filter, query);
  const loading = !history.updated && !history.error && !feed.rows.length;
  const updated = snapshot ? live.updated : history.updated;
  const show_recent_speed = !feed.active && feed.recent_speed !== null;
  const searching = Boolean(query.trim());

  function selectLlmOnly(value: boolean) {
    setLlmOnly(value);
    try {
      localStorage.setItem(traffic_preference, String(value));
    } catch {
      // The filter still works for this session without local storage.
    }
  }

  function updateLabel() {
    if (paused) return "Paused";
    if (updated) return snapshot ? "Updated" : "History";
    return history.error ? "Unavailable" : "Connecting…";
  }

  function sourceNotice() {
    if (stopped) return "Gateway stopped. Showing recorded requests.";
    if (live.error)
      return paused
        ? "Live connection unavailable."
        : "Reconnecting to the gateway. Showing recorded requests.";
    if (snapshot === null)
      return "Worker progress unavailable. Showing recorded requests.";
    if (!snapshot) return;
    if (!snapshot.workers) return "Waiting for a gateway worker.";
    if (!snapshot.reporting)
      return llm_only
        ? "The gateway reports counts for all traffic. Showing saved LLM requests."
        : "The gateway reports counts only. Showing saved requests.";
    if (snapshot.reporting < snapshot.workers)
      return `${snapshot.reporting} of ${snapshot.workers} workers reporting progress. ${llm_only ? "Live LLM counts may be incomplete." : "The gateway total includes all workers."}`;
    if (snapshot.in_flight !== feed.tracked)
      return "Gateway traffic and individual requests are sampled separately.";
  }

  function emptyMessage() {
    if (loading) return "Reading recent requests…";
    if (searching) return "No matching requests";
    if (selected === "active")
      return llm_only ? "No LLM requests in flight" : "No requests in flight";
    if (selected === "errors")
      return `No errors in the last ${RECENT_WINDOW_MINUTES} minutes`;
    if (history.error) return "Request history unavailable";
    if (llm_only)
      return `No LLM requests in the last ${RECENT_WINDOW_MINUTES} minutes`;
    if (feed.in_flight)
      return `No saved requests in the last ${RECENT_WINDOW_MINUTES} minutes`;
    return `No requests in the last ${RECENT_WINDOW_MINUTES} minutes`;
  }

  const notice = sourceNotice();
  const delay = delayedWriteAge(snapshot?.oldest_pending_write_ms);
  return (
    <section className="live-page">
      <header className="live-heading">
        <h1>Live requests</h1>
        <span
          className="live-window"
          title="Recent requests by start time, plus all ongoing requests"
        >
          <Clock3 size={14} /> Last {RECENT_WINDOW_MINUTES} min
        </span>
        <span className="live-last-update">
          {updateLabel()} {updated ? clock.format(updated) : ""}
        </span>
        <button
          type="button"
          disabled={!paused && !updated && !history.error}
          onClick={togglePause}
        >
          {paused ? <Play size={14} /> : <Pause size={14} />}
          {paused ? "Resume" : "Pause"}
        </button>
      </header>

      <div className="live-summary">
        <dl className="live-totals">
          <div
            title={
              llm_only
                ? "In-flight LLM requests confirmed by worker progress"
                : "Total in flight across all gateway workers"
            }
          >
            <dt>
              <Activity /> {llm_only ? "LLM in flight" : "In flight (total)"}
            </dt>
            <dd>{countLabel(stopped ? 0 : feed.in_flight)}</dd>
          </div>
          <div
            title={
              show_recent_speed
                ? "Median receive speed of recent requests. Speeds from saved sizes are estimates."
                : "Combined receive speed of in-flight requests reporting progress"
            }
          >
            <dt>
              <ArrowDownToLine />{" "}
              {show_recent_speed ? "Median speed" : "Receiving"}
            </dt>
            <dd>
              {speedLabel(show_recent_speed ? feed.recent_speed : feed.speed)}
            </dd>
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

        {(delay || notice) && (
          <div className="live-source">
            <div>
              {delay && (
                <div className="live-write-delay">
                  <CircleAlert size={14} aria-hidden="true" />
                  <strong role="status">Saving is delayed.</strong>
                  Oldest queued event · {delay}
                </div>
              )}
              {notice && <span>{notice}</span>}
            </div>
            <button type="button" onClick={onGateway}>
              View gateway <ChevronRight size={13} />
            </button>
          </div>
        )}
      </div>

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
      <div className="live-controls">
        <div role="group" aria-label="Filter requests">
          {filters.map(({ id, label, count }) => (
            <button
              type="button"
              key={id}
              aria-pressed={selected === id}
              onClick={() => setFilter(id)}
            >
              {label} <span>{count}</span>
            </button>
          ))}
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={llm_only}
          className="live-llm-toggle"
          onClick={() => selectLlmOnly(!llm_only)}
        >
          <span aria-hidden="true" />
          LLM only
        </button>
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
          <span>Model / operation</span>
          <span>Provider</span>
          <span>Status</span>
          <span>Elapsed</span>
          <span>Transfer</span>
          <span title="Received bytes divided by elapsed time">Avg. speed</span>
          <span>Tokens</span>
        </div>
        {rows.length ? (
          <TrafficList
            key={llm_only + ":" + selected + ":" + query}
            rows={rows}
            max_speed={feed.max_speed}
            onOpen={onOpen}
          />
        ) : (
          <div className="live-empty" role="status">
            <Clock3 size={22} />
            {emptyMessage()}
            {!loading && (llm_only || searching || selected !== "all") && (
              <button
                type="button"
                onClick={() => {
                  setQuery("");
                  setFilter("all");
                  if (llm_only) selectLlmOnly(false);
                }}
              >
                {llm_only ? "Show all traffic" : "Show all requests"}
              </button>
            )}
          </div>
        )}
      </div>
    </section>
  );
}

// Five minutes can span thousands of requests. Keep the entire filtered
// list scrollable, but only mount the viewport and a few rows on either side.
const ROW_HEIGHT = 58;
const OVERSCAN = 8;

function TrafficList({
  rows,
  max_speed,
  onOpen,
}: {
  rows: FeedRow[];
  max_speed: number;
  onOpen: LiveProps["onOpen"];
}) {
  const list = useRef<HTMLDivElement>(null);
  const [viewport, setViewport] = useState({ top: 0, height: 0 });
  useLayoutEffect(() => {
    const element = list.current!;
    function measure() {
      setViewport({ top: element.scrollTop, height: element.clientHeight });
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    element.addEventListener("scroll", measure);
    return () => {
      observer.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, []);
  const height = rows.length * ROW_HEIGHT;
  const top = Math.max(0, Math.min(viewport.top, height - viewport.height));
  const first = Math.max(0, Math.floor(top / ROW_HEIGHT) - OVERSCAN);
  const end = Math.min(
    rows.length,
    Math.ceil((top + viewport.height) / ROW_HEIGHT) + OVERSCAN,
  );
  return (
    <div className="live-list" ref={list}>
      <div
        style={{
          paddingTop: first * ROW_HEIGHT,
          paddingBottom: height - end * ROW_HEIGHT,
        }}
      >
        {rows.slice(first, end).map((row) => (
          <TrafficRow
            key={
              row.started_at_ms +
              ":" +
              row.request_id +
              ":" +
              (row.recorded?.row_id ?? "")
            }
            row={row}
            max_speed={max_speed}
            onOpen={onOpen}
          />
        ))}
      </div>
    </div>
  );
}

function CompactionIcon() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.1"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <path d="M2.4 3v8.5a2.1 2.1 0 0 0 2.1 2.1H7M9 2.4h2.5a2.1 2.1 0 0 1 2.1 2.1V13" />
      <path d="M5.75 6.5h4.5M5.75 9.5H8.5" />
      <g fill="currentColor" stroke="none">
        <circle cx="2.4" cy="3" r="1.3" />
        <circle cx="13.6" cy="13" r="1.3" />
      </g>
    </svg>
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
  const { recorded, tone, speed } = row;
  const { compaction, fast } = modelIndicators(row);
  const images = liveImageLabels(row);
  const { title, subtitle, icon } = liveModelLabels(row);
  const OperationIcon = icon && operationIcons[icon];
  const date = new Date(row.started_at_ms);
  const valid_date = Number.isFinite(date.getTime());
  const today = new Date().toDateString() === date.toDateString();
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
      <span title={title}>
        <span className="live-model">
          <strong>{title}</strong>
          {OperationIcon && (
            <span
              className="live-media"
              title={icon === "mic" ? "Transcription" : title}
              aria-hidden="true"
            >
              <OperationIcon size={15} />
            </span>
          )}
          {images.input && (
            <span
              className="live-media"
              role="img"
              aria-label={images.input}
              title={images.input}
            >
              <ImageIcon size={15} aria-hidden="true" />
            </span>
          )}
          {images.generation && (
            <span
              className="live-media"
              role="img"
              aria-label={images.generation}
              title={images.generation}
            >
              <ImagePlus size={15} aria-hidden="true" />
            </span>
          )}
          {compaction && (
            <span role="img" aria-label="Compaction" title="Context compaction">
              <CompactionIcon />
            </span>
          )}
          {fast && (
            <span
              className="live-fast"
              role="img"
              aria-label="Fast"
              title="Fast · Priority service tier"
            >
              <Zap size={14} fill="currentColor" aria-hidden="true" />
            </span>
          )}
        </span>
        <small>{subtitle}</small>
      </span>
      <span
        title={[row.provider_id, row.account_id].filter(Boolean).join(" · ")}
      >
        <strong>{row.provider_id || "—"}</strong>
        <small>{row.account_id || "—"}</small>
      </span>
      <span
        className="live-status"
        title={
          tone === "pending"
            ? [
                row.status && `HTTP ${row.status}`,
                "No completion time recorded",
              ]
                .filter(Boolean)
                .join(" · ")
            : undefined
        }
      >
        <i />
        {row.status_label}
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
          tokenLabel(
            "Input",
            row.input_tokens,
            row.input_image_tokens,
            row.input_text_tokens,
          ),
          tokenLabel(
            "Output",
            row.output_tokens,
            row.output_image_tokens,
            row.output_text_tokens,
          ),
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
      style={{ height: ROW_HEIGHT }}
      data-tone={tone}
      type="button"
      onClick={() => onOpen(recorded)}
      title={label}
    >
      {content}
    </button>
  ) : (
    <div
      className="live-columns live-row"
      style={{ height: ROW_HEIGHT }}
      data-tone={tone}
      title={label}
    >
      {content}
    </div>
  );
}
