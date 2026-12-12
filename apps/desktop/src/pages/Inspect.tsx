import {
  createElement,
  useLayoutEffect,
  useRef,
  type Dispatch,
  type SetStateAction,
} from "react";
import { Network, Server, UsersRound, ArrowRight } from "lucide-react";
import { type InvestigationChange } from "../inspect/app";
import "../inspect/app";
import { useGateway } from "../lib/gateway";
import { requestKey, numberField, stringField } from "../inspect/format";
import { RequestContext } from "../components/investigation/RequestContext";
import type { RequestSummary, RequestDetail } from "../lib/types";
import type { AccountDirectory } from "./Accounts";
import type { RoutingFocus as PolicyFocus } from "../components/routing/routing-paths";
import "./inspect.css";

interface InspectProps {
  change?: InvestigationChange;
  onChange: (value: InvestigationChange) => void;
  show_path: boolean;
  editing?: string;
  setEditing: Dispatch<SetStateAction<string | undefined>>;
  onHide: () => void;
  onPolicy: (focus: PolicyFocus) => void;
  onManage: (name: "accounts" | "gateway" | "configuration") => void;
  directory: AccountDirectory;
  onRequest: (request: RequestSummary) => void;
}

// A link from a session can point to an exchange outside the loaded log page.
function summaryFromDetail(detail: RequestDetail): RequestSummary | undefined {
  const data = detail.request;
  const request_id = stringField(data, "request_id");
  const ts = numberField(data, "ts");
  if (!request_id || ts === undefined) return;
  return {
    request_id,
    ts,
    day: detail.day,
    row_id: detail.row_id,
    model: stringField(data, "model") ?? null,
    session_id: stringField(data, "session_id") ?? null,
    provider_id: stringField(data, "provider_id") ?? null,
    account_id: stringField(data, "account_id") ?? null,
    inbound_req_url: stringField(data, "inbound_req_url") ?? null,
    inbound_req_method: stringField(data, "inbound_req_method") ?? null,
    endpoint: stringField(data, "endpoint") ?? null,
    request_error: stringField(data, "request_error") ?? null,
    status: numberField(data, "status") ?? null,
    inbound_resp_status: numberField(data, "inbound_resp_status") ?? null,
    outbound_resp_status: numberField(data, "outbound_resp_status") ?? null,
    request_classification: null,
  };
}

export default function Inspect({
  change,
  onChange,
  show_path,
  editing,
  setEditing,
  onHide,
  onPolicy,
  directory,
  onManage,
  onRequest,
}: InspectProps) {
  const inspector = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = inspector.current!;
    function update(event: Event) {
      const value = (event as CustomEvent<InvestigationChange>).detail;
      onChange(value);
      const current = value.request ?? value.detail;
      setEditing((previous) =>
        current && requestKey(current) === previous ? previous : undefined,
      );
    }
    element.addEventListener("investigation-change", update);
    return () => element.removeEventListener("investigation-change", update);
  }, [onChange, setEditing]);
  const request =
    change?.request ?? (change?.detail && summaryFromDetail(change.detail));
  const context = show_path && change?.view === "requests";
  const editor = request && editing === requestKey(request);
  return (
    <div
      className="investigation"
      data-context={context}
      data-editing={context && !!editor}
    >
      <div
        ref={inspector}
        className="inspector-container"
        aria-label="Request and session inspector"
      >
        {createElement("inspect-app")}
      </div>
      {change?.view === "requests" &&
        (request ? (
          <RequestContext
            key={requestKey(request)}
            request={request}
            detail={change.detail}
            directory={directory}
            onAccounts={() => onManage("accounts")}
            onPolicy={onPolicy}
            onRequest={onRequest}
            editing={!!editor}
            onEdit={(active) =>
              setEditing(active ? requestKey(request) : undefined)
            }
            onHide={onHide}
          />
        ) : (
          <ConnectionGuide
            onManage={onManage}
            onPolicy={onPolicy}
            directory={directory}
            change={change}
          />
        ))}
    </div>
  );
}

function ConnectionGuide({
  change,
  onManage,
  onPolicy,
  directory,
}: Pick<InspectProps, "onManage" | "onPolicy" | "directory" | "change">) {
  const { data, error } = useGateway();
  const count = directory.accounts.data?.length;
  return (
    <aside className="context-pane connect-guide" aria-label="Connection setup">
      <h2>
        {change?.count || change?.filtered ? "Connection" : "Connect a tool"}
      </h2>
      <p>
        Use the API base URL in your tool. Select a profile in Routing for a
        custom path.
      </p>
      <button type="button" onClick={() => onManage("gateway")}>
        <Server size={17} />
        <span>
          Gateway
          <small>
            {error
              ? "Check gateway status"
              : data?.address
                ? "http://" + data.address + "/v1"
                : "View connection"}
          </small>
        </span>
        <ArrowRight size={14} />
      </button>
      <button type="button" onClick={() => onManage("accounts")}>
        <UsersRound size={17} />
        <span>
          {count === 0 ? "Add account" : "Accounts"}
          <small>
            {count === undefined ? "View credentials" : count + " configured"}
          </small>
        </span>
        <ArrowRight size={14} />
      </button>
      <button type="button" onClick={() => onPolicy({})}>
        <Network size={17} />
        <span>
          Routing map<small>Profiles, routes and targets</small>
        </span>
        <ArrowRight size={14} />
      </button>
    </aside>
  );
}
