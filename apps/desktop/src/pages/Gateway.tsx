import { useEffect, useRef, useState } from "react";
import { Check, Copy, Play, RefreshCw, RotateCw, Square } from "lucide-react";
import { ErrorMessage, PageHeading } from "../components/Feedback";
import { GatewayPersistence } from "../components/GatewayPersistence";
import { configurationMessage, useGateway } from "../lib/gateway";
import { api, browser } from "../lib/api";
import { useResource } from "../lib/useResource";
import "./gateway.css";

type Operation = "start" | "stop" | "reload";

const commands = {
  start: api.start,
  stop: api.stop,
  reload: api.reload,
};

const progress = {
  start: "Starting gateway…",
  stop: "Stopping Tokn’s gateway process…",
  reload: "Reloading configuration…",
};

const worker_labels = {
  current: "Current",
  stale: "Stale",
  exiting: "Draining",
};

const readRuntime = () => api.runtimeStatus({ include_persistence: true });

function GatewayLines() {
  return (
    <svg
      className="gateway-lines"
      viewBox="0 0 306 112"
      preserveAspectRatio="xMaxYMid slice"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      aria-hidden="true"
    >
      <path d="M0 11h72c30 0 34 45 66 45h40c31 0 35 43 65 43h63" />
      <path d="M0 56h306" />
      <path d="M0 101h72c30 0 34-45 66-45h40c31 0 35-43 65-43h63" />
      <g fill="var(--ui-surface)">
        <circle cx="72" cy="11" r="4" />
        <circle cx="72" cy="101" r="4" />
        <circle cx="158" cy="56" r="7" />
        <circle cx="243" cy="13" r="4" />
        <circle cx="243" cy="99" r="4" />
      </g>
    </svg>
  );
}

export function Gateway({ active }: { active: boolean }) {
  const gateway = useGateway();
  const configuration = useResource(api.gatewayConfiguration);
  const runtime = useResource(readRuntime);
  const [pending, setPending] = useState<Operation | null>(null);
  const [action_error, setActionError] = useState("");
  const [message, setMessage] = useState("");
  const [copy_error, setCopyError] = useState("");
  const [copied, setCopied] = useState("");
  const was_active = useRef(active);

  useEffect(() => {
    // The saved listeners may have changed in Configuration while we were away.
    if (active && !was_active.current) {
      void configuration.refresh();
      void runtime.refresh();
      void gateway.refresh();
    }
    was_active.current = active;
  }, [active, configuration.refresh, runtime.refresh, gateway.refresh]);

  useEffect(() => {
    if (!active || pending) return;
    const timer = window.setInterval(() => void runtime.refresh(), 5000);
    return () => window.clearInterval(timer);
  }, [active, pending, runtime.refresh]);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(""), 2000);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const live = runtime.error ? undefined : runtime.data;
  const managed = gateway.data?.ownership === "managed";
  const external = gateway.data?.ownership === "external";
  const can_start =
    live === null && gateway.data?.ownership === "none" && !gateway.error;
  const local = gateway.data?.ownership === "local";
  const can_reload = local || !!live;
  const endpoint = gateway.data?.address
    ? `http://${gateway.data.address}/v1`
    : "";
  const workers = live?.workers ?? [];
  const serving = workers.filter(
    (worker) => worker.weight > 0 && worker.state !== "exiting",
  ).length;
  const in_flight = workers.reduce((sum, worker) => sum + worker.in_flight, 0);
  const state = gateway.error ? undefined : gateway.data?.state;
  const listeners = configuration.data?.listeners ?? [];

  async function refresh() {
    await Promise.all([
      configuration.refresh(),
      runtime.refresh(),
      gateway.refresh(),
    ]);
  }

  async function act(operation: Operation) {
    if (pending) return;
    setPending(operation);
    setActionError("");
    setMessage("");
    try {
      const result = await commands[operation]();
      setMessage(
        typeof result === "string"
          ? result
          : operation === "start"
            ? "Gateway started."
            : "Tokn released its gateway process.",
      );
    } catch (error) {
      setActionError(String(error));
    } finally {
      await refresh();
      setPending(null);
    }
  }

  async function copy(value: string) {
    setCopyError("");
    try {
      await navigator.clipboard.writeText(value);
      setCopied(value);
    } catch {
      setCopyError("Couldn’t copy the address. Select it to copy manually.");
    }
  }

  function copyButton(value: string, label: string, compact = false) {
    const done = copied === value;
    const Icon = done ? Check : Copy;
    return (
      <button
        type="button"
        className={compact ? "gateway-copy-compact" : "gateway-copy"}
        aria-label={label}
        title={done ? "Copied" : label}
        onClick={() => void copy(value)}
      >
        <Icon size={compact ? 13 : 15} aria-hidden="true" />
        <span className={compact ? "sr-only" : undefined} aria-live="polite">
          {done ? "Copied" : "Copy"}
        </span>
      </button>
    );
  }

  return (
    <div className="gateway-page">
      <PageHeading title="Gateway">
        <button
          type="button"
          disabled={!!pending || configuration.loading}
          onClick={() => void refresh()}
        >
          <RefreshCw size={14} aria-hidden="true" />
          Refresh
        </button>
      </PageHeading>

      <section className="gateway-summary" aria-label="Gateway management">
        <div className="gateway-endpoint">
          <GatewayLines />
          <div className="gateway-status" role="status">
            <span className="gateway-health" data-state={state}>
              {state === "running"
                ? "Running"
                : state === "starting"
                  ? "Starting"
                  : state === "stopped"
                    ? "Stopped"
                    : gateway.error
                      ? "Status unavailable"
                      : "Checking…"}
            </span>
            {managed && <span>Managed by Tokn</span>}
            {external && <span>Started outside Tokn</span>}
            {local && gateway.data?.version && (
              <span>{gateway.data.version}</span>
            )}
            {(managed || local) && gateway.data?.pid != null && (
              <span>PID {gateway.data.pid}</span>
            )}
          </div>
          <div className="gateway-address">
            <div>
              <h2>Default API base URL</h2>
              <code>{endpoint || "—"}</code>
            </div>
            {endpoint && copyButton(endpoint, "Copy API base URL")}
          </div>
        </div>
        <div className="gateway-management">
          <p role="status">
            {pending
              ? progress[pending]
              : local
                ? configurationMessage(gateway.data)
                : managed
                  ? "Stop releases only the process Tokn started. Other workers can keep serving."
                  : external || live
                    ? "Only the process owner can stop this gateway. Reload uses the saved configuration."
                    : can_start
                      ? "Start the local gateway with the saved configuration."
                      : gateway.error || runtime.error
                        ? "Refresh to check the local process and frontend."
                        : "Checking the local process and frontend…"}
          </p>
          <div className="actions">
            {!browser && (managed || (!external && !live)) && (
              <button
                type="button"
                className={managed ? "" : "primary"}
                disabled={!!pending || (!managed && !can_start)}
                onClick={() => void act(managed ? "stop" : "start")}
              >
                {managed ? (
                  <Square size={13} aria-hidden="true" />
                ) : (
                  <Play size={14} aria-hidden="true" />
                )}
                {managed ? "Stop gateway" : "Start gateway"}
              </button>
            )}
            <button
              type="button"
              disabled={!!pending || !can_reload}
              onClick={() => void act("reload")}
            >
              <RotateCw size={14} aria-hidden="true" />
              Reload configuration
            </button>
          </div>
        </div>
      </section>

      <ErrorMessage
        error={action_error || gateway.error || gateway.data?.last_error || ""}
      />
      <ErrorMessage error={runtime.error} />
      <ErrorMessage error={copy_error} />
      {message && (
        <p className="notice" role="status">
          {message}
        </p>
      )}

      {workers.length > 0 && <GatewayPersistence workers={workers} />}

      <section className="gateway-section" aria-labelledby="frontend-heading">
        <header>
          <h2 id="frontend-heading">Configured listeners</h2>
          <span role="status">
            {live
              ? `Frontend listening · PID ${live.frontend_pid}`
              : live === null
                ? local
                  ? "Running in process"
                  : "Frontend offline"
                : runtime.error
                  ? "Frontend status unavailable"
                  : "Checking frontend…"}
          </span>
        </header>
        <ErrorMessage
          error={
            configuration.error && configuration.data
              ? `Showing previously loaded listeners. ${configuration.error}`
              : configuration.error
          }
        />
        {configuration.data && (
          <div className="table-wrap gateway-table">
            <table>
              <caption className="sr-only">Configured listeners</caption>
              <thead>
                <tr>
                  <th scope="col">Listener</th>
                  <th scope="col">Type</th>
                  <th scope="col">Bind address</th>
                  <th scope="col">Client authentication</th>
                </tr>
              </thead>
              <tbody>
                {listeners.map((listener) => (
                  <tr key={listener.id}>
                    <th scope="row">{listener.id}</th>
                    <td>
                      {listener.kind === "llm_api" ? "API" : "Forward proxy"}
                    </td>
                    <td>
                      <div className="gateway-bind">
                        <code>{listener.address}</code>
                        {copyButton(
                          listener.address,
                          `Copy ${listener.id} bind address`,
                          true,
                        )}
                      </div>
                    </td>
                    <td>
                      {listener.client_auth === "local_keys"
                        ? "Local keys"
                        : "None"}
                    </td>
                  </tr>
                ))}
                {listeners.length === 0 && (
                  <tr>
                    <td colSpan={4}>No listeners are configured.</td>
                  </tr>
                )}
              </tbody>
            </table>
            <div className="gateway-config-source">
              <span>Configuration file</span>
              <code>{configuration.data.config_path}</code>
            </div>
          </div>
        )}
        {configuration.loading && !configuration.data && (
          <p className="gateway-note" role="status">
            Loading configured listeners…
          </p>
        )}
      </section>

      <section className="gateway-section" aria-labelledby="backend-heading">
        <header>
          <h2 id="backend-heading">Workers</h2>
          {live && (
            <span>
              {serving} serving · {in_flight.toLocaleString()} in flight
            </span>
          )}
        </header>
        {workers.length ? (
          <div className="table-wrap gateway-table gateway-worker-table">
            <table>
              <caption className="sr-only">Gateway workers</caption>
              <thead>
                <tr>
                  <th scope="col">Worker</th>
                  <th scope="col">Version</th>
                  <th scope="col">State</th>
                  <th scope="col">Traffic weight</th>
                  <th scope="col">In flight</th>
                </tr>
              </thead>
              <tbody>
                {workers.map((worker) => (
                  <tr key={worker.worker_id}>
                    <th scope="row">
                      <code>{worker.worker_id}</code>
                      {worker.worker_id === live?.main_worker_id && (
                        <small>Primary</small>
                      )}
                    </th>
                    <td>{worker.version ?? "—"}</td>
                    <td>
                      <span
                        className="gateway-worker-state"
                        data-state={worker.state}
                      >
                        {worker_labels[worker.state]}
                      </span>
                    </td>
                    <td>{worker.weight.toLocaleString()}</td>
                    <td>{worker.in_flight.toLocaleString()}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="gateway-note" role="status">
            {live
              ? "The frontend is listening. No workers are registered."
              : live === null
                ? local
                  ? "The in-process gateway serves requests without a separate worker."
                  : "Workers appear when the gateway starts."
                : runtime.error
                  ? "Worker status is unavailable."
                  : "Checking for workers…"}
          </p>
        )}
      </section>
    </div>
  );
}
