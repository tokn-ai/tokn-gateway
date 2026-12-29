import assert from "node:assert/strict";
import { accountDraft, draftChanges, hasChanges } from "./draft";

const account = { label: "Work", tier: "active", enabled: true } as const;
const saved = accountDraft(account);
assert.equal(draftChanges(account, saved), null);
assert.equal(hasChanges(account, saved), false);

// A trailing space while typing must survive until the next word.
const typing = draftChanges(account, { ...saved, label: "Work " });
assert.ok(typing);
assert.equal(accountDraft(account, typing).label, "Work ");
assert.equal(hasChanges(account, typing), false);

const rename = draftChanges(account, { ...saved, label: "Work account" });
assert.ok(rename);
const demoted = { ...account, tier: "fallback" } as const;
assert.deepEqual(accountDraft(demoted, rename), {
  label: "Work account",
  activation: "fallback",
});
const select = draftChanges(demoted, { ...saved, activation: "only" });
assert.ok(select);
assert.deepEqual(accountDraft({ ...demoted, label: "New name" }, select), {
  label: "New name",
  activation: "only",
});
assert.equal(hasChanges(demoted, select), true);
assert.equal(
  accountDraft({ ...account, enabled: false }).activation,
  "disabled",
);
