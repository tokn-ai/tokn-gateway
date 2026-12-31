import { useId, useRef, useState, type KeyboardEvent } from "react";
import {
  BarChart3,
  Check,
  KeyRound,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Trash2,
} from "lucide-react";
import type { AccountEdit, AccountSummary } from "../../lib/types";
import { ErrorMessage } from "../Feedback";
import { AccountUsage, type RecordedUsage } from "../AccountUsage";
import { accountDraft, hasChanges, type AccountDraft } from "./draft";
import { usedPercent, type QuotaCheck } from "./usage";

const tabs = [
  { id: "settings", label: "Settings", icon: SlidersHorizontal },
  { id: "credentials", label: "Credentials", icon: KeyRound },
  { id: "usage", label: "Usage", icon: BarChart3 },
] as const;
export type AccountTab = (typeof tabs)[number]["id"];
const activation_options = [
  { id: "active", label: "Active", description: "Try this account first." },
  {
    id: "fallback",
    label: "Fallback",
    description: "Use if active accounts can’t serve a request.",
  },
  {
    id: "disabled",
    label: "Disabled",
    description: "Skip this account and keep its credentials.",
  },
] as const;
const date = (seconds: number | null) =>
  seconds != null ? new Date(seconds * 1000).toLocaleString() : "Not reported";
const percent = (value: number) => Math.max(0, Math.min(100, value));
const words = (value: string) => value.replaceAll("_", " ");

export function AccountDetails({
  account,
  peers,
  initial_tab,
  working,
  usage,
  quota,
  checking_id,
  draft,
  message = "",
  load_error = "",
  onDraftChange,
  onSave,
  onCheck,
  onBusyChange,
}: {
  account: AccountSummary;
  peers: AccountSummary[];
  initial_tab: AccountTab;
  working: boolean;
  usage: RecordedUsage;
  quota?: QuotaCheck;
  checking_id?: string;
  draft: AccountDraft;
  message?: string;
  load_error?: string;
  onDraftChange: (draft: AccountDraft) => void;
  onSave: (edit: AccountEdit) => Promise<void>;
  onCheck: (force: boolean) => Promise<void>;
  onBusyChange: (busy: boolean) => void;
}) {
  const [active_tab, setActiveTab] = useState<AccountTab>(initial_tab);
  const [usage_loaded, setUsageLoaded] = useState(initial_tab === "usage");
  const probe = quota?.probe;
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [removing, setRemoving] = useState(false);
  const tab_refs = useRef<Array<HTMLButtonElement | null>>([]);
  const body_ref = useRef<HTMLDivElement>(null);
  const detail_id = useId();
  const pending = working || !!busy;
  const store_busy = pending || checking_id != null;
  const active_peers = peers.filter(
    (peer) => peer.enabled && peer.tier === "active",
  );
  const options = peers.length
    ? [
        activation_options[0],
        {
          id: "only",
          label: "Use only",
          description: `Move other active ${account.provider} accounts to fallback.`,
        } as const,
        ...activation_options.slice(1),
      ]
    : activation_options;
  const dirty = hasChanges(account, draft);

  function selectTab(tab: AccountTab) {
    setActiveTab(tab);
    if (tab === "usage") setUsageLoaded(true);
    body_ref.current?.scrollTo({ top: 0 });
  }

  function navigateTabs(
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) {
    let next = index;
    if (event.key === "ArrowRight") next = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft")
      next = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    else return;
    event.preventDefault();
    selectTab(tabs[next].id);
    tab_refs.current[next]?.focus();
  }

  async function run(action: string, operation: () => Promise<void>) {
    if (pending) return;
    setBusy(action);
    onBusyChange(true);
    setError("");
    try {
      await operation();
    } catch (error) {
      setError(String(error));
    } finally {
      setBusy("");
      onBusyChange(false);
    }
  }

  async function check(force: boolean) {
    await run(force ? "refreshing" : "checking", () => onCheck(force));
  }

  async function save() {
    if (!dirty) return;
    await run("saving", async () => {
      const edit: AccountEdit = {
        action: "update",
        id: account.id,
        label: draft.label.trim() || null,
        activation: draft.activation,
      };
      await onSave(edit);
    });
  }

  async function remove() {
    await run("removing", async () => {
      const edit: AccountEdit = { action: "remove", id: account.id };
      await onSave(edit);
    });
  }

  function discard() {
    if (pending) return;
    setError("");
    onDraftChange(accountDraft(account));
  }

  const progress =
    busy === "saving"
      ? "Saving settings…"
      : busy === "checking"
        ? "Checking provider…"
        : busy === "refreshing"
          ? "Refreshing credentials…"
          : busy === "removing"
            ? "Removing account…"
            : "Applying change…";

  return (
    <section className="account-detail" aria-label={`Manage ${account.id}`}>
      <div
        className="account-detail-tabs"
        role="tablist"
        aria-label="Account details"
      >
        {tabs.map((tab, index) => (
          <button
            key={tab.id}
            ref={(element) => {
              tab_refs.current[index] = element;
            }}
            id={`${detail_id}-${tab.id}-tab`}
            role="tab"
            aria-selected={active_tab === tab.id}
            aria-controls={`${detail_id}-${tab.id}-panel`}
            tabIndex={active_tab === tab.id ? 0 : -1}
            onClick={() => selectTab(tab.id)}
            onKeyDown={(event) => navigateTabs(event, index)}
          >
            <tab.icon size={15} />
            {tab.label}
          </button>
        ))}
      </div>
      <div className="account-detail-body" ref={body_ref}>
        <ErrorMessage error={error} />
        <ErrorMessage error={load_error} />
        {message && (
          <div className="notice account-detail-feedback" role="status">
            {message}
          </div>
        )}
        <div
          className="account-tabpanel"
          id={`${detail_id}-settings-panel`}
          role="tabpanel"
          aria-labelledby={`${detail_id}-settings-tab`}
          tabIndex={0}
          hidden={active_tab !== "settings"}
        >
          <section className="account-detail-section">
            <fieldset
              disabled={pending}
              className="account-form account-settings-form"
            >
              <label>
                Display name
                <input
                  value={draft.label}
                  placeholder={account.id}
                  onChange={(event) =>
                    onDraftChange({ ...draft, label: event.target.value })
                  }
                  onBlur={() => {
                    const label = draft.label.trim();
                    if (label !== draft.label)
                      onDraftChange({ ...draft, label });
                  }}
                />
              </label>
              <div className="account-setting-id">
                <span>Account ID</span>
                <code>{account.id}</code>
              </div>
              <fieldset className="account-activation-options">
                <legend>Account activation</legend>
                {options.map((option) => (
                  <label
                    className={draft.activation === option.id ? "selected" : ""}
                    key={option.id}
                  >
                    <input
                      type="radio"
                      name={`${detail_id}-activation`}
                      disabled={
                        option.id === "only" &&
                        account.enabled &&
                        account.tier === "active" &&
                        !active_peers.length
                      }
                      aria-label={option.label}
                      aria-describedby={`${detail_id}-${option.id}`}
                      value={option.id}
                      checked={draft.activation === option.id}
                      onChange={() =>
                        onDraftChange({ ...draft, activation: option.id })
                      }
                    />
                    {option.label}
                    <span id={`${detail_id}-${option.id}`}>
                      {option.description}
                    </span>
                  </label>
                ))}
              </fieldset>
              <p className="account-help">
                {draft.activation === "only" && active_peers.length > 0
                  ? `Saving moves ${active_peers.map((peer) => peer.label || peer.id).join(", ")} to fallback. Disabled accounts stay disabled.`
                  : "Activation applies to all profiles that use this account."}
              </p>
            </fieldset>
          </section>
          <section className="account-remove">
            {!removing ? (
              <>
                <div>
                  <h3>Remove local account</h3>
                  <p className="account-help">
                    Remove this account and its credential from the local store.
                  </p>
                </div>
                <button
                  className="account-remove-trigger"
                  disabled={pending}
                  onClick={() => setRemoving(true)}
                >
                  <Trash2 size={14} />
                  Remove account
                </button>
              </>
            ) : (
              <div className="account-remove-confirmation">
                <strong>Remove {account.id}?</strong>
                <p>
                  This removes its local credential. Routes selecting this
                  account may stop working. Provider access is not revoked.
                </p>
                <div className="account-inline-actions">
                  <button disabled={pending} onClick={() => setRemoving(false)}>
                    Keep account
                  </button>
                  <button
                    className="danger"
                    disabled={store_busy}
                    onClick={() => void remove()}
                  >
                    {busy === "removing" ? "Removing…" : "Remove account"}
                  </button>
                </div>
              </div>
            )}
          </section>
        </div>
        <div
          className="account-tabpanel"
          id={`${detail_id}-credentials-panel`}
          role="tabpanel"
          aria-labelledby={`${detail_id}-credentials-tab`}
          tabIndex={0}
          hidden={active_tab !== "credentials"}
        >
          <section className="account-detail-section">
            <div className="account-section-heading">
              <h3>Credentials &amp; quota</h3>
              <span
                className={`account-health ${account.credential_status === "stored" ? "" : "account-health-warning"}`}
              >
                {words(account.credential_status)} locally
              </span>
            </div>
            <dl className="account-facts">
              <div>
                <dt>Account ID</dt>
                <dd className="account-id">{account.id}</dd>
              </div>
              <div>
                <dt>Credential type</dt>
                <dd>{words(account.credential_kind)}</dd>
              </div>
              <div>
                <dt>Expires</dt>
                <dd>{date(account.expires_at)}</dd>
              </div>
              <div>
                <dt>Last refreshed</dt>
                <dd>{date(account.last_refresh)}</dd>
              </div>
            </dl>
            <p className="account-help">
              Local status describes stored credentials. Check with the provider
              for current authentication and quota.
            </p>
            <div className="account-inline-actions">
              <button
                className="primary"
                disabled={store_busy || account.credential_status === "missing"}
                onClick={() => void check(false)}
              >
                <ShieldCheck size={15} />
                {busy === "checking" || (checking_id === account.id && !busy)
                  ? "Checking…"
                  : "Check status & quota"}
              </button>
              {account.can_refresh && (
                <button disabled={store_busy} onClick={() => void check(true)}>
                  <RefreshCw size={15} />
                  {busy === "refreshing"
                    ? "Refreshing…"
                    : "Refresh credentials"}
                </button>
              )}
            </div>
          </section>
          {quota?.error && <ErrorMessage error={quota.error} />}
          {probe && (
            <section
              className="account-detail-section account-quota"
              aria-label="Provider authentication and quota"
            >
              <div className="account-section-heading">
                <h3>Provider quota</h3>
                <span
                  className={`account-health ${probe.authentication === "failed" ? "account-health-warning" : ""}`}
                >
                  Auth: {probe.authentication}
                </span>
              </div>
              <p className="account-help">
                Checked {date(probe.checked_at)}
                {probe.plan ? ` · ${probe.plan}` : ""}
              </p>
              {probe.message && (
                <p className="account-quota-message" role="status">
                  {probe.message}
                </p>
              )}
              {probe.quota_status === "unsupported" ? (
                <p className="account-help">
                  This provider does not report quota.
                </p>
              ) : probe.quota_status === "unavailable" ? (
                <p className="account-help">
                  Quota is unavailable. Remaining allowance is unknown.
                </p>
              ) : (
                <>
                  {(probe.headline || probe.credits != null) && (
                    <p className="account-quota-headline">
                      {probe.headline || `Credits · ${probe.credits}`}
                    </p>
                  )}
                  <div className="account-quota-grid">
                    {probe.metered && (
                      <div className="account-quota-bucket">
                        <span className="account-quota-label">
                          {probe.metered.label}
                        </span>
                        {probe.metered.entitlement != null ? (
                          <>
                            <strong>
                              {probe.metered.remaining.toLocaleString()}{" "}
                              <small>remaining</small>
                            </strong>
                            {probe.metered.entitlement > 0 && (
                              <>
                                <span className="account-help">
                                  of{" "}
                                  {probe.metered.entitlement.toLocaleString()}{" "}
                                  allowance
                                </span>
                                <progress
                                  aria-label={`${probe.metered.label} remaining`}
                                  max={100}
                                  value={percent(
                                    (probe.metered.remaining /
                                      probe.metered.entitlement) *
                                      100,
                                  )}
                                />
                              </>
                            )}
                          </>
                        ) : (
                          <strong>Unlimited</strong>
                        )}
                      </div>
                    )}
                    {probe.secondary.map((bucket, index) => {
                      const used_percent = usedPercent(bucket);
                      const remaining_percent =
                        used_percent != null
                          ? 100 - percent(used_percent)
                          : undefined;
                      return (
                        <div
                          className="account-quota-bucket"
                          key={`${bucket.label}-${index}`}
                        >
                          <span className="account-quota-label">
                            {bucket.label}
                          </span>
                          <strong>
                            {remaining_percent != null
                              ? `${remaining_percent.toFixed(1)}%`
                              : bucket.used != null
                                ? bucket.used.toLocaleString()
                                : "—"}{" "}
                            <small>
                              {remaining_percent != null
                                ? "remaining"
                                : bucket.used != null
                                  ? "used"
                                  : "not reported"}
                            </small>
                          </strong>
                          {used_percent != null && (
                            <span className="account-help">
                              {used_percent.toFixed(1)}% used
                              {bucket.total != null && bucket.total > 0
                                ? ` of ${bucket.total.toLocaleString()}`
                                : ""}
                            </span>
                          )}
                          {used_percent == null &&
                            bucket.total != null &&
                            bucket.total > 0 && (
                              <span className="account-help">
                                {bucket.total.toLocaleString()} allowance
                              </span>
                            )}
                          {remaining_percent != null && (
                            <progress
                              aria-label={`${bucket.label} remaining`}
                              max={100}
                              value={remaining_percent}
                            />
                          )}
                          {bucket.reset_at_ms != null && (
                            <span className="account-quota-reset">
                              Resets{" "}
                              {new Date(bucket.reset_at_ms).toLocaleString()}
                            </span>
                          )}
                        </div>
                      );
                    })}
                  </div>
                  {probe.reset_date && (
                    <p className="account-help">Resets {probe.reset_date}</p>
                  )}
                </>
              )}
            </section>
          )}
        </div>
        <div
          className="account-tabpanel"
          id={`${detail_id}-usage-panel`}
          role="tabpanel"
          aria-labelledby={`${detail_id}-usage-tab`}
          tabIndex={0}
          hidden={active_tab !== "usage"}
        >
          {usage_loaded && (
            <AccountUsage account={account} usage={usage} disabled={pending} />
          )}
        </div>
      </div>
      <footer className="account-detail-actions">
        <span
          className={`account-detail-save-state ${dirty ? "is-dirty" : ""}`}
          role="status"
        >
          {pending
            ? progress
            : checking_id != null
              ? "Refreshing quotas…"
              : dirty
                ? "Unsaved settings"
                : "All settings saved"}
        </span>
        <div className="account-inline-actions">
          <button disabled={pending || !dirty} onClick={discard}>
            Discard edits
          </button>
          <button
            className="primary"
            disabled={store_busy || !dirty}
            onClick={() => void save()}
          >
            <Check size={15} />
            {busy === "saving" ? "Saving…" : "Save changes"}
          </button>
        </div>
      </footer>
    </section>
  );
}
