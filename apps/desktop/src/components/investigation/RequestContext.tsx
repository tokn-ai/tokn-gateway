import { useState } from "react";
import {
  ArrowRight,
  Boxes,
  ChevronRight,
  CircleUserRound,
  Cloud,
  Cpu,
  PanelRightClose,
  UsersRound,
} from "lucide-react";
import { recordedModel, requestOutcome } from "../../inspect/format";
import { routingSummary } from "../../inspect/routing-summary";
import type { RequestDetail, RequestSummary } from "../../lib/types";
import type { AccountDirectory } from "../../pages/Accounts";
import type { RoutingFocus as PolicyFocus } from "../routing/routing-paths";
import { SavedPolicy } from "./SavedPolicy";
import { SessionFollowUp } from "./SessionFollowUp";

export interface ContextProps {
  request: RequestSummary;
  detail?: RequestDetail;
  directory: AccountDirectory;
  onAccounts: () => void;
  onPolicy: (focus: PolicyFocus) => void;
  onRequest: (request: RequestSummary) => void;
  editing: boolean;
  onEdit: (editing: boolean) => void;
  onHide: () => void;
}

export function RequestContext(props: ContextProps) {
  const { request, directory, onAccounts, onHide, editing } = props;
  const [alternatives, setAlternatives] = useState(false);
  const { account_id, provider_id, model } = request;
  const accounts = directory.accounts;
  const account = accounts.data?.find(
    (item) =>
      item.id === account_id && (!provider_id || item.provider === provider_id),
  );
  const others =
    accounts.data?.filter(
      (item) => item.id !== account_id && item.provider === provider_id,
    ) ?? [];
  const issue = requestOutcome(request).tone === "error";
  const routing = routingSummary(props.detail?.request.ctx_json);
  return (
    <aside className="context-pane" aria-label="Request context">
      <div className="context-title">
        <h2>{editing ? "Edit policy" : "Request path"}</h2>
        <button
          type="button"
          aria-label="Hide request context"
          title="Hide request context"
          onClick={onHide}
        >
          <PanelRightClose size={15} />
        </button>
      </div>
      {!editing && (
        <section className="recorded-path" aria-label="Recorded request">
          <ol>
            <li>
              <Cloud size={15} />
              <div>
                <span>Provider</span>
                <strong>{provider_id || "Not recorded"}</strong>
              </div>
            </li>
            <li>
              <Cpu size={15} />
              <div>
                <span>Model</span>
                <strong>{recordedModel(model) ?? "Not recorded"}</strong>
              </div>
            </li>
            <li>
              <CircleUserRound size={15} />
              <div>
                <span>Account</span>
                <strong>{account_id || "Not recorded"}</strong>
              </div>
            </li>
          </ol>
          {routing && (
            <div
              className="recorded-decision"
              aria-label="Recorded routing decision"
            >
              <h3>Recorded routing</h3>
              {routing.policy && <p>{routing.policy}</p>}
              {routing.decision && <strong>{routing.decision}</strong>}
            </div>
          )}
          {account ? (
            <button
              type="button"
              className="context-action"
              onClick={() => directory.open(account.id, "credentials")}
            >
              <Boxes size={14} /> Status &amp; quota <ChevronRight size={14} />
            </button>
          ) : (
            <button
              type="button"
              className="context-action"
              onClick={onAccounts}
            >
              <UsersRound size={14} />
              {accounts.loading ? "Reading accounts…" : "Manage accounts"}
              <ChevronRight size={14} />
            </button>
          )}
          {account_id && !account && !accounts.loading && (
            <p>
              {accounts.error
                ? "Account list unavailable."
                : "No matching account in the current store."}
            </p>
          )}
          {others.length > 0 && (
            <div className="other-accounts">
              <button
                className="context-link"
                type="button"
                aria-expanded={alternatives}
                onClick={() => setAlternatives(!alternatives)}
              >
                <ChevronRight size={13} />
                {others.length} other {provider_id}{" "}
                {others.length === 1 ? "account" : "accounts"}
              </button>
              {alternatives && (
                <>
                  <p>
                    Account status is shared across profiles. Each profile can
                    restrict its pool.
                  </p>
                  {others.map((item) => (
                    <button
                      type="button"
                      key={item.id}
                      title={item.id}
                      onClick={() => directory.open(item.id, "settings")}
                    >
                      <strong>{item.label || item.id}</strong>
                      <span>{item.enabled ? item.tier : "disabled"}</span>
                    </button>
                  ))}
                </>
              )}
            </div>
          )}
        </section>
      )}
      <SavedPolicy {...props} />
      {!editing && issue && request.session_id && (
        <SessionFollowUp request={request} onRequest={props.onRequest} />
      )}
      {!editing && account && (
        <button
          className="context-link manage-accounts"
          type="button"
          onClick={onAccounts}
        >
          All accounts <ArrowRight size={13} />
        </button>
      )}
    </aside>
  );
}
