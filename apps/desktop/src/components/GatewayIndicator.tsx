import { Check, ChevronDown, Copy } from "lucide-react";
import { useEffect, useState } from "react";
import { browser } from "../lib/api";
import { useGateway } from "../lib/gateway";

export function GatewayIndicator({
  active,
  onOpen,
}: {
  active: boolean;
  onOpen: () => void;
}) {
  const { data, error } = useGateway();
  const [feedback, setFeedback] = useState("");
  const state = error ? "unavailable" : (data?.state ?? "checking");
  const owner =
    data?.ownership === "managed"
      ? "App managed"
      : data?.ownership === "external"
        ? "External"
        : "";
  const address = !error && data?.address ? `http://${data.address}/v1` : "";
  const label =
    state === "running"
      ? "Running"
      : state === "starting"
        ? "Starting"
        : state === "stopped"
          ? "Stopped"
          : state === "checking"
            ? "Checking gateway…"
            : "Status unavailable";
  useEffect(() => {
    if (!feedback) return;
    const timer = window.setTimeout(() => setFeedback(""), 2400);
    return () => window.clearTimeout(timer);
  }, [feedback]);

  async function copy() {
    try {
      await navigator.clipboard.writeText(address);
      setFeedback("Copied");
    } catch {
      setFeedback("Copy manually in Gateway");
    }
  }

  return (
    <div className="gateway-indicator">
      <button
        type="button"
        className="gateway-shortcut"
        onClick={onOpen}
        title={
          browser
            ? "Gateway status and controls"
            : "Gateway and process ownership (⌘3)"
        }
        aria-label={"Gateway · " + label + " " + owner}
        aria-expanded={active}
        aria-keyshortcuts={browser ? undefined : "Meta+3 Control+3"}
      >
        <span className="gateway-light" data-state={state} />
        <span className="gateway-state-label">{label}</span>
        {!error && owner && <span className="gateway-scope">{owner}</span>}
        <ChevronDown size={13} aria-hidden="true" />
      </button>
      {address && (
        <button
          type="button"
          className="endpoint-shortcut"
          aria-label="Copy gateway API base URL"
          title={`Copy ${address}`}
          onClick={() => void copy()}
        >
          <code>{data?.address}/v1</code>
          {feedback === "Copied" ? <Check size={13} /> : <Copy size={13} />}
        </button>
      )}
      <span className="endpoint-feedback" role="status">
        {feedback}
      </span>
    </div>
  );
}
