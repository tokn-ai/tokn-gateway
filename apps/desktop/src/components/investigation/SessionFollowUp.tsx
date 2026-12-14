import { useState } from "react";
import { ArrowUpRight, History } from "lucide-react";
import { api } from "../../lib/tauri";
import type { RequestPage, RequestSummary } from "../../lib/types";
import { formatTimestamp, requestOutcome } from "../../inspect/format";
import type { ContextProps } from "./RequestContext";

export function SessionFollowUp({
  request,
  onRequest,
}: Pick<ContextProps, "request" | "onRequest">) {
  const [result, setResult] = useState<RequestSummary | null>();
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  async function check() {
    if (!request.session_id || loading) return;
    setLoading(true);
    setError("");
    setResult(undefined);
    try {
      const page = await api.inspect<RequestPage>({
        kind: "requests",
        session_id: request.session_id,
        day: request.day,
        limit: 10,
      });
      setResult(
        page.requests.find(
          (row) =>
            row.day === request.day &&
            row.session_id === request.session_id &&
            row.ts > request.ts,
        ) ?? null,
      );
    } catch (reason) {
      setError(String(reason));
    } finally {
      setLoading(false);
    }
  }
  return (
    <section className="follow-up">
      <h3>After a retry</h3>
      <p>
        Retry in your tool, then check this session for later requests on{" "}
        {request.day} UTC.
      </p>
      <button
        type="button"
        className="context-link"
        disabled={loading}
        onClick={() => void check()}
      >
        <History size={14} />
        {loading ? "Checking…" : "Check for later requests"}
      </button>
      {error && <p role="alert">{error}</p>}
      {result === null && <p role="status">No later request found that day.</p>}
      {result && (
        <button
          type="button"
          className="follow-result"
          onClick={() => onRequest(result)}
        >
          <span>
            Latest · {formatTimestamp(result.ts, "utc", true)} UTC
            <br />
            {result.account_id ?? result.model ?? result.request_id}
          </span>
          <b data-tone={requestOutcome(result).tone}>
            {requestOutcome(result).label}
          </b>
          <ArrowUpRight size={13} />
        </button>
      )}
    </section>
  );
}
