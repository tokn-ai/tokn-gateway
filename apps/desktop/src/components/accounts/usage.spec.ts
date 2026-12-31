import assert from "node:assert/strict";
import type { AccountProbe, UsageSummary } from "../../lib/types";
import { quotaLines, quotaWarning, usageByAccount, usedPercent } from "./usage";

const row: UsageSummary = {
  account: "office",
  provider: "team",
  model: "first",
  requests: 2,
  input_tokens: 100,
  output_tokens: 60,
  cached_tokens: 80,
};
const totals = usageByAccount([
  row,
  { ...row, model: "second", requests: 1, input_tokens: 90 },
  { ...row, account: "home" },
  { ...row, account: null },
]);
assert.equal(totals.size, 2);
assert.deepEqual(totals.get("office"), { requests: 3, tokens: 310 });
assert.deepEqual(totals.get("home"), { requests: 2, tokens: 160 });

const probe: AccountProbe = {
  checked_at: 10,
  authentication: "current",
  quota_status: "available",
  plan: null,
  headline: "Provider summary",
  credits: "53185.1338460000",
  reset_date: null,
  metered: null,
  secondary: [
    { label: "5h usage", percent_used: 0 },
    { label: "weekly usage", percent_used: 68.42 },
    { label: "monthly", used: 3, total: 4 },
    { label: "requests", used: 10, total: 0 },
    { label: "other", total: 30 },
  ],
  message: null,
};
assert.deepEqual(
  quotaLines(probe).map(({ label, value, percent }) => [label, value, percent]),
  [
    ["5h", "0% used", 0],
    ["weekly", "68.4% used", 68.42],
    ["monthly", "75% used", 75],
    ["requests", "10 used", undefined],
    ["other", "Not reported", undefined],
    ["Credits", "53185.1338460000", undefined],
  ],
);
assert.equal(
  usedPercent({ label: "5h", used: 10, total: 20, percent_used: 0 }),
  0,
);
for (const credits of ["0.00", "unlimited", "available", "none", null]) {
  assert.deepEqual(
    quotaLines({ ...probe, secondary: [], credits }),
    credits == null ? [] : [{ label: "Credits", value: credits }],
  );
}
for (const [entitlement, value] of [
  [undefined, "Unlimited"],
  [0, "0 left"],
  [300, "0 / 300 left"],
] as const) {
  const metered = { label: "premium_interactions", remaining: 0, entitlement };
  assert.deepEqual(
    quotaLines({ ...probe, metered, secondary: [], credits: null }),
    [{ label: "premium interactions", value }],
  );
}

const provider = "team";
assert.equal(quotaWarning({ provider, probe }), undefined);
assert.equal(quotaWarning({ provider, error: "Busy" }), "Check failed");
assert.equal(
  quotaWarning({ provider, probe: { ...probe, quota_status: "unsupported" } }),
  undefined,
);
assert.equal(
  quotaWarning({ provider, probe: { ...probe, quota_status: "unavailable" } }),
  "Quota unavailable",
);
assert.equal(
  quotaWarning({ provider, probe: { ...probe, authentication: "failed" } }),
  "Authentication failed",
);
