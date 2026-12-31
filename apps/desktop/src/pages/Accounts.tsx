import { createPortal } from "react-dom";
import { useEffect, useRef, useState } from "react";
import {
  ChevronDown,
  Gauge,
  LoaderCircle,
  Plus,
  RefreshCw,
  Search,
  UsersRound,
} from "lucide-react";
import { api } from "../lib/api";
import { configurationMessage, useGateway } from "../lib/gateway";
import { useResource } from "../lib/useResource";
import type {
  AccountActivation,
  AccountEdit,
  AccountSummary,
} from "../lib/types";
import { ErrorMessage, PageHeading } from "../components/Feedback";
import { Modal } from "../components/Modal";
import { useAccountUsage } from "../components/AccountUsage";
import { AccountList } from "../components/accounts/AccountList";
import { AddAccount } from "../components/accounts/AddAccount";
import { useAccountQuotas } from "../components/accounts/useAccountQuotas";
import { quotaWarning } from "../components/accounts/usage";
import {
  AccountDetails,
  type AccountTab,
} from "../components/accounts/AccountDetails";
import {
  accountDraft,
  activationOf,
  draftChanges,
  hasChanges,
  type AccountDraft,
} from "../components/accounts/draft";
import "./accounts.css";

export function useAccountDirectory() {
  const snapshot = useResource(api.accounts);
  const accounts = {
    ...snapshot,
    data: snapshot.data?.accounts,
    revision: snapshot.data?.revision,
  };
  const [selected, setSelected] = useState<{
    id: string;
    tab: AccountTab;
  } | null>(null);
  const [message, setMessage] = useState("");
  function open(id: string, tab: AccountTab) {
    setMessage("");
    setSelected({ id, tab });
  }
  return { accounts, selected, setSelected, open, message, setMessage };
}
export type AccountDirectory = ReturnType<typeof useAccountDirectory>;

export function Accounts({
  active,
  directory_state,
}: {
  active: boolean;
  directory_state: AccountDirectory;
}) {
  const {
    accounts,
    selected,
    setSelected,
    open,
    message: confirmation,
    setMessage,
  } = directory_state;
  const gateway = useGateway();
  const message =
    confirmation &&
    `${confirmation} ${gateway.error ? "Gateway status unavailable." : configurationMessage(gateway.data)}`;
  const directory = useRef<HTMLDivElement>(null);
  const [adding, setAdding] = useState(false);
  const [working, setWorking] = useState(false);
  const [search, setSearch] = useState("");
  const [provider_filter, setProviderFilter] = useState("");
  const [activation_filter, setActivationFilter] = useState<
    AccountActivation | ""
  >("");
  const [drafts, setDrafts] = useState(
    () => new Map<string, Partial<AccountDraft>>(),
  );
  const all_accounts = accounts.data ?? [];
  const providers = [
    ...new Set(all_accounts.map((account) => account.provider)),
  ];
  const visible = all_accounts.filter(
    (account) =>
      (!provider_filter || account.provider === provider_filter) &&
      (!activation_filter || activationOf(account) === activation_filter) &&
      `${account.id} ${account.label ?? ""} ${account.provider} ${account.username ?? ""}`
        .toLowerCase()
        .includes(search.trim().toLowerCase()),
  );
  const account = all_accounts.find((item) => item.id === selected?.id);
  const usage = useAccountUsage(
    Boolean((active || account) && all_accounts.length),
  );
  const quotas = useAccountQuotas(accounts.data, () =>
    // Pick up any token rotation once per batch. A quota check must not
    // silently rebase open drafts onto someone else's settings changes.
    accounts.refresh((next) => next.revision === accounts.revision),
  );
  const { checks, progress } = quotas;
  const issues = [...checks.values()].filter(quotaWarning).length;
  const draft_ids = new Set(
    all_accounts
      .filter((item) => hasChanges(item, drafts.get(item.id)))
      .map((item) => item.id),
  );
  const draft_count = draft_ids.size;
  const loading = accounts.loading && !accounts.data;
  const load_failed = Boolean(accounts.error && !accounts.data);
  const empty = Boolean(accounts.data && !all_accounts.length);

  const was_active = useRef(false);
  useEffect(() => {
    // A CLI switch may have happened while this drawer was closed. Preserve
    // the revision underlying any unsaved edits, so stale writes still fail.
    if (active && !was_active.current && !draft_count && !selected && !progress)
      void accounts.refresh();
    was_active.current = active;
  }, [active, draft_count, selected, progress, accounts.refresh]);

  function updateDraft(account: AccountSummary, draft: AccountDraft) {
    const changes = draftChanges(account, draft);
    setDrafts((current) => {
      const next = new Map(current);
      if (changes) next.set(account.id, changes);
      else next.delete(account.id);
      return next;
    });
  }

  async function save(edit?: AccountEdit) {
    if (edit) {
      if (!accounts.revision)
        throw new Error("Refresh accounts before saving.");
      const updated = await api.editAccount(accounts.revision, edit);
      accounts.setData(updated);
      if (edit.action === "remove") {
        setSelected(null);
        requestAnimationFrame(() =>
          directory.current?.focus({ preventScroll: true }),
        );
      }
      setDrafts((current) => {
        const next = new Map(current);
        next.delete(edit.id);
        return next;
      });
    } else {
      await accounts.refresh();
    }
    // The gateway watches the credential store. An explicit reload here
    // would publish the same change twice or race the file watcher.
    await gateway.refresh();
    setMessage(
      !edit
        ? "Account added."
        : edit.action === "remove"
          ? "Account removed."
          : "Account saved.",
    );
  }

  function clearFilters() {
    setSearch("");
    setProviderFilter("");
    setActivationFilter("");
  }

  return (
    <div className="accounts-page" ref={directory} tabIndex={-1}>
      <PageHeading
        title="Accounts"
        description={
          all_accounts.length ? (
            <>
              {all_accounts.length}{" "}
              {all_accounts.length === 1 ? "account" : "accounts"} ·{" "}
              {providers.length}{" "}
              {providers.length === 1 ? "provider" : "providers"}
              <span role="status">
                {progress
                  ? ` · Checking ${progress.position} of ${progress.total}`
                  : checks.size > 0 && ` · ${checks.size} checked`}
                {!progress && issues > 0 && (
                  <span className="account-check-warning">
                    {" "}
                    · {issues} {issues === 1 ? "issue" : "issues"}
                  </span>
                )}
              </span>
            </>
          ) : undefined
        }
      >
        <div className="actions">
          <button
            type="button"
            className="accounts-refresh"
            disabled={accounts.loading || working || !!progress}
            onClick={() => {
              void accounts.refresh();
              if (all_accounts.length) void usage.refresh();
            }}
            aria-label="Refresh accounts"
            title="Refresh accounts and recorded usage"
          >
            <RefreshCw size={15} aria-hidden="true" />
          </button>
          {all_accounts.length > 0 && (
            <button
              type="button"
              disabled={accounts.loading || working || !quotas.canRefresh}
              title="Check provider quotas for all accounts with credentials, including filtered accounts"
              onClick={() => void quotas.refresh()}
            >
              {progress ? (
                <LoaderCircle
                  className="accounts-loading-icon"
                  size={15}
                  aria-hidden="true"
                />
              ) : (
                <Gauge size={15} aria-hidden="true" />
              )}
              Refresh quotas
            </button>
          )}
          {!empty && (
            <button
              type="button"
              className="primary"
              disabled={working || !!progress}
              onClick={() => setAdding(true)}
            >
              <Plus size={16} aria-hidden="true" />
              Add account
            </button>
          )}
        </div>
      </PageHeading>
      {!load_failed && <ErrorMessage error={accounts.error} />}
      {message && !account && (
        <div className="notice" role="status">
          {message}
        </div>
      )}
      {adding && (
        <AddAccount
          return_focus={directory}
          onSaved={() => save()}
          onClose={() => setAdding(false)}
        />
      )}
      {all_accounts.length > 0 && (
        <div className="accounts-toolbar">
          <label className="accounts-search">
            <Search size={16} aria-hidden="true" />
            <input
              aria-label="Search accounts"
              type="search"
              disabled={working}
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              placeholder="Search accounts…"
            />
          </label>
          {(providers.length > 1 || provider_filter) && (
            <label className="accounts-filter">
              <select
                aria-label="Filter by provider"
                disabled={working}
                value={provider_filter}
                onChange={(event) => setProviderFilter(event.target.value)}
              >
                <option value="">All providers</option>
                {providers.map((provider) => (
                  <option key={provider}>{provider}</option>
                ))}
              </select>
              <ChevronDown size={14} aria-hidden="true" />
            </label>
          )}
          <label className="accounts-filter">
            <select
              aria-label="Filter by routing status"
              disabled={working}
              value={activation_filter}
              onChange={(event) =>
                setActivationFilter(
                  event.target.value as AccountActivation | "",
                )
              }
            >
              <option value="">All statuses</option>
              <option value="active">Active</option>
              <option value="fallback">Fallback</option>
              <option value="disabled">Disabled</option>
            </select>
            <ChevronDown size={14} aria-hidden="true" />
          </label>
        </div>
      )}
      {draft_count > 0 && (
        <p className="accounts-draft-note" role="status">
          <span className="accounts-draft-dot" />
          {draft_count} unsaved {draft_count === 1 ? "draft" : "drafts"}
        </p>
      )}
      {loading ? (
        <div className="accounts-empty" role="status">
          <LoaderCircle
            className="accounts-loading-icon"
            size={21}
            aria-hidden="true"
          />
          <span>Loading accounts…</span>
        </div>
      ) : load_failed ? (
        <div className="accounts-empty accounts-load-error">
          <h2>Couldn’t load accounts</h2>
          <ErrorMessage error={accounts.error} />
          <button type="button" onClick={() => void accounts.refresh()}>
            <RefreshCw size={15} aria-hidden="true" />
            Try again
          </button>
        </div>
      ) : !all_accounts.length ? (
        <div className="accounts-empty">
          <div className="accounts-empty-symbol">
            <UsersRound size={24} strokeWidth={1.6} aria-hidden="true" />
          </div>
          <h2>No accounts yet</h2>
          <p>Add a provider account to route requests through Tokn.</p>
          <button
            type="button"
            className="primary"
            disabled={working}
            onClick={() => setAdding(true)}
          >
            <Plus size={16} aria-hidden="true" />
            Add account
          </button>
        </div>
      ) : !visible.length ? (
        <div className="accounts-empty">
          <Search size={24} strokeWidth={1.6} aria-hidden="true" />
          <h2>No accounts match</h2>
          <p>Try another search or reset the filters.</p>
          <button type="button" disabled={working} onClick={clearFilters}>
            Clear filters
          </button>
        </div>
      ) : (
        <AccountList
          accounts={visible}
          total_count={all_accounts.length}
          draft_ids={draft_ids}
          usage={usage}
          checks={checks}
          checking_id={progress?.id}
          working={working}
          onOpen={open}
        />
      )}
      {account &&
        selected &&
        createPortal(
          <Modal
            title={account.label || account.id}
            description={`${account.provider} · ${account.username || account.id}`}
            class_name="account-panel"
            return_focus={directory}
            busy={working}
            onClose={() => setSelected(null)}
          >
            <AccountDetails
              key={account.id}
              initial_tab={selected.tab}
              account={account}
              peers={all_accounts.filter(
                (other) =>
                  other.id !== account.id &&
                  other.provider === account.provider,
              )}
              working={working}
              usage={usage}
              quota={checks.get(account.id)}
              checking_id={progress?.id}
              message={message}
              load_error={accounts.error}
              draft={accountDraft(account, drafts.get(account.id))}
              onDraftChange={(draft) => updateDraft(account, draft)}
              onSave={save}
              onCheck={(force) => quotas.check(account, force)}
              onBusyChange={setWorking}
            />
          </Modal>,
          document.body,
        )}
    </div>
  );
}
