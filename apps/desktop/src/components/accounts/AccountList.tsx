import { useId, useMemo } from "react";
import { ChevronRight, Gauge, LoaderCircle } from "lucide-react";
import type { AccountSummary } from "../../lib/types";
import type { RecordedUsage } from "../AccountUsage";
import { number } from "../Feedback";
import type { AccountTab } from "./AccountDetails";
import {
  quotaLines,
  quotaWarning,
  usageByAccount,
  type QuotaCheck,
} from "./usage";
import "./AccountList.css";

interface AccountListProps {
  accounts: AccountSummary[];
  total_count: number;
  draft_ids: ReadonlySet<string>;
  usage: RecordedUsage;
  checks: ReadonlyMap<string, QuotaCheck>;
  checking_id?: string;
  working: boolean;
  onOpen: (id: string, tab: AccountTab) => void;
}

const credential_labels: Record<string, string> = {
  api_key: "API key",
  oauth: "OAuth",
  access_token: "Access token",
};

function credentialLabel(kind: string) {
  return credential_labels[kind] ?? kind.replaceAll("_", " ");
}

function credentialStatus(status: string) {
  if (status === "stored") return "Stored locally";
  if (status === "expired") return "Expired";
  if (status === "missing") return "Missing";
  return status.replaceAll("_", " ");
}

export function AccountList({
  accounts,
  total_count,
  draft_ids,
  usage,
  checks,
  checking_id,
  working,
  onOpen,
}: AccountListProps) {
  const list_id = useId();
  const totals = useMemo(() => usageByAccount(usage.data ?? []), [usage.data]);
  const groups = new Map<string, AccountSummary[]>();
  for (const account of accounts) {
    const group = groups.get(account.provider);
    if (group) group.push(account);
    else groups.set(account.provider, [account]);
  }

  return (
    <section className="account-directory" aria-label="Provider accounts">
      {[...groups].map(([provider, group], index) => (
        <section
          className="account-directory-group"
          aria-labelledby={`${list_id}-provider-${index}`}
          key={provider}
        >
          <header className="account-directory-columns">
            <h2 id={`${list_id}-provider-${index}`}>
              <span className="account-provider-symbol" aria-hidden="true">
                {provider.slice(0, 1).toUpperCase() || "?"}
              </span>
              {provider || "Unknown provider"}
              <span className="account-provider-count">{group.length}</span>
            </h2>
            <span>Routing</span>
            <span className="account-credentials-heading">Credentials</span>
            <span>Last 24h</span>
            <span>Provider quota</span>
          </header>
          <ul className="account-directory-rows">
            {group.map((account, row) => {
              const name = account.label || account.username || account.id;
              const identity =
                account.username &&
                account.username !== name &&
                account.username !== account.id
                  ? `${account.username} · ${account.id}`
                  : name !== account.id
                    ? account.id
                    : "";
              const activation = account.enabled ? account.tier : "disabled";
              const credential_kind = credentialLabel(account.credential_kind);
              const credential_status = credentialStatus(
                account.credential_status,
              );
              const has_draft = draft_ids.has(account.id);
              const { requests, tokens } = totals.get(account.id) ?? {
                requests: 0,
                tokens: 0,
              };
              const check = checks.get(account.id);
              const checked_at = check?.probe?.checked_at;
              const row_id = `${list_id}-${index}-${row}`;
              return (
                <li key={account.id}>
                  <button
                    type="button"
                    className="account-directory-row"
                    disabled={working}
                    aria-haspopup="dialog"
                    aria-label={`Open ${name}. Account ID ${account.id}. ${activation} routing. ${credential_kind}, ${credential_status.toLowerCase()}.${has_draft ? " Unsaved edits." : ""}`}
                    onClick={() => onOpen(account.id, "settings")}
                  >
                    <span className="account-directory-identity">
                      <span className="account-directory-name-line">
                        <strong title={name}>{name}</strong>
                        {has_draft && (
                          <span className="account-directory-draft">
                            Unsaved
                          </span>
                        )}
                      </span>
                      {identity && (
                        <span
                          className="account-directory-account-id"
                          title={identity}
                        >
                          {identity}
                        </span>
                      )}
                    </span>
                    <span className="account-directory-routing">
                      <span
                        className={`account-directory-activation account-directory-activation-${activation}`}
                      >
                        <span aria-hidden="true" />
                        {activation}
                      </span>
                    </span>
                    <span className="account-directory-credentials">
                      <span className="account-directory-credential-kind">
                        {credential_kind}
                      </span>
                      <span
                        className={`account-directory-credential-status ${account.credential_status === "stored" ? "" : "account-directory-credential-warning"}`}
                      >
                        {credential_status}
                      </span>
                    </span>
                    <ChevronRight
                      className="account-directory-chevron"
                      size={15}
                      aria-hidden="true"
                    />
                  </button>
                  <button
                    type="button"
                    className="account-usage-shortcut"
                    disabled={working}
                    aria-haspopup="dialog"
                    aria-label={`Recorded usage for ${name}`}
                    aria-describedby={`${row_id}-usage`}
                    title={
                      usage.error ||
                      (usage.data
                        ? `Last 24h · ${requests.toLocaleString()} requests · ${tokens.toLocaleString()} tokens`
                        : "Loading recorded usage")
                    }
                    onClick={() => onOpen(account.id, "usage")}
                  >
                    <span className="account-mobile-heading">Last 24h</span>
                    <span id={`${row_id}-usage`}>
                      {usage.error ? (
                        <span className="account-check-warning">
                          Unavailable
                        </span>
                      ) : !usage.data ? (
                        "Loading…"
                      ) : (
                        <>
                          <strong>
                            {number(requests)}{" "}
                            {requests === 1 ? "request" : "requests"}
                          </strong>
                          <span>
                            {number(tokens)} {tokens === 1 ? "token" : "tokens"}
                          </span>
                        </>
                      )}
                    </span>
                  </button>
                  <button
                    type="button"
                    className="account-quota-shortcut"
                    title={
                      checked_at != null
                        ? `Status & quota · Checked ${new Date(checked_at * 1000).toLocaleString()}`
                        : "Status & quota"
                    }
                    disabled={working}
                    aria-haspopup="dialog"
                    aria-label={`Status & quota for ${name}`}
                    aria-describedby={`${row_id}-quota`}
                    onClick={() => onOpen(account.id, "credentials")}
                  >
                    <span className="account-mobile-heading">
                      Provider quota
                    </span>
                    <span
                      id={`${row_id}-quota`}
                      className="account-quota-lines"
                    >
                      <InlineQuota
                        missing={account.credential_status === "missing"}
                        checking={checking_id === account.id}
                        check={check}
                      />
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
      {accounts.length !== total_count && (
        <footer className="account-directory-footer" role="status">
          Showing {accounts.length} of {total_count} accounts
        </footer>
      )}
    </section>
  );
}

function InlineQuota({
  missing,
  checking,
  check,
}: {
  missing: boolean;
  checking: boolean;
  check?: QuotaCheck;
}) {
  if (missing) return "Missing credential";
  if (checking)
    return (
      <span className="account-quota-prompt">
        <LoaderCircle
          className="accounts-loading-icon"
          size={14}
          aria-hidden="true"
        />
        Checking…
      </span>
    );
  if (!check)
    return (
      <span className="account-quota-prompt">
        <Gauge size={14} aria-hidden="true" />
        Status &amp; quota
      </span>
    );
  const { probe } = check;
  const warning = quotaWarning(check);
  const notice = warning && (
    <span className="account-check-warning">{warning}</span>
  );
  if (probe?.quota_status !== "available") return notice || "Not supported";
  const lines = quotaLines(probe);
  return (
    <>
      {notice}
      {!lines.length && (probe.headline || probe.plan || "Not reported")}
      {lines.map(({ label, value, percent }, index) => (
        <span
          className="account-quota-line"
          data-exhausted={percent != null && percent >= 100}
          key={index}
        >
          <span>{label}</span>
          {percent != null && (
            <progress aria-hidden="true" max={100} value={percent} />
          )}
          <strong>{value}</strong>
        </span>
      ))}
    </>
  );
}
