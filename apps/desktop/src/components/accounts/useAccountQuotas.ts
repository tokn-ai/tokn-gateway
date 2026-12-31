import { useEffect, useState } from "react";
import { api } from "../../lib/api";
import type { AccountSummary } from "../../lib/types";
import type { QuotaCheck } from "./usage";

export function useAccountQuotas(
  accounts: AccountSummary[] | undefined,
  onChecked: () => Promise<void>,
) {
  const [checks, setChecks] = useState(new Map<string, QuotaCheck>());
  const [progress, setProgress] = useState<{
    id: string;
    position: number;
    total: number;
  }>();
  const eligible = (accounts ?? []).filter(
    (account) => account.credential_status !== "missing",
  );

  useEffect(() => {
    // Filters must not evict a result, but removing or replacing an account must.
    if (!accounts) return;
    setChecks((previous) => {
      const next = new Map<string, QuotaCheck>();
      for (const { id, provider, credential_status } of accounts) {
        const check = previous.get(id);
        if (credential_status !== "missing" && check?.provider === provider)
          next.set(id, check);
      }
      return next.size === previous.size ? previous : next;
    });
  }, [accounts]);

  async function check(targets: AccountSummary[], force = false) {
    if (progress || !targets.length) return;
    try {
      // Each probe may need the same nonblocking credential-store lock.
      // Publish each result immediately and keep checking after a failure.
      for (const [index, { id, provider }] of targets.entries()) {
        setProgress({ id, position: index + 1, total: targets.length });
        let result: QuotaCheck;
        try {
          result = { provider, probe: await api.probeAccount(id, force) };
        } catch (error) {
          result = { provider, error: String(error) };
        }
        setChecks((current) => new Map(current).set(id, result));
      }
      await onChecked();
    } finally {
      setProgress(undefined);
    }
  }

  return {
    checks,
    progress,
    canRefresh: eligible.length > 0 && !progress,
    refresh: () => check(eligible),
    check: (account: AccountSummary, force: boolean) => check([account], force),
  };
}
