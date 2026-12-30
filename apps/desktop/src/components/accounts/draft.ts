import type { AccountActivation, AccountSummary } from "../../lib/types";

type Settings = Pick<AccountSummary, "label" | "tier" | "enabled">;
export interface AccountDraft {
  label: string;
  activation: AccountActivation | "only";
}

export const activationOf = (account: Settings): AccountActivation =>
  account.enabled ? account.tier : "disabled";

export function accountDraft(
  account: Settings,
  changes?: Partial<AccountDraft>,
): AccountDraft {
  return {
    label: changes?.label ?? account.label ?? "",
    activation: changes?.activation ?? activationOf(account),
  };
}

// A switch on a peer can change this account's tier while its label is
// being edited. Only retain the fields the user actually changed.
export function draftChanges(account: Settings, draft: AccountDraft) {
  const changes: Partial<AccountDraft> = {};
  if (draft.label !== (account.label ?? "")) changes.label = draft.label;
  if (draft.activation !== activationOf(account))
    changes.activation = draft.activation;
  if (changes.label === undefined && changes.activation === undefined)
    return null;
  return changes;
}

export function hasChanges(account: Settings, draft?: Partial<AccountDraft>) {
  return (
    (draft?.label !== undefined &&
      draft.label.trim() !== (account.label ?? "")) ||
    (draft?.activation !== undefined &&
      draft.activation !== activationOf(account))
  );
}
