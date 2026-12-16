import {
  formatMilliseconds,
  jsonRecord,
  numberField,
  stringField,
} from "./format.js";

function describeDecision(value: unknown): string | undefined {
  const decision = jsonRecord(value);
  if (!decision) return;
  switch (decision.outcome) {
    case "selected": {
      const provider = stringField(decision, "provider_id");
      return provider ? `Selected ${provider}` : "Original destination";
    }
    case "cooling_down": {
      const remaining = numberField(decision, "retry_after_ms");
      const parts = ["Cooldown"];
      const cause = jsonRecord(decision.cause);
      if (cause) {
        const provider = stringField(cause, "provider_id");
        const status = numberField(cause, "status");
        const source =
          cause.source === "credential_refresh"
            ? "credential refresh"
            : cause.source === "upstream"
              ? "upstream"
              : undefined;
        if (
          provider &&
          source &&
          status !== undefined &&
          Number.isInteger(status)
        ) {
          parts.push(`${provider} ${source} HTTP ${status}`);
        }
      }
      if (
        remaining !== undefined &&
        Number.isSafeInteger(remaining) &&
        remaining >= 0
      ) {
        parts.push(`${formatMilliseconds(remaining)} remaining at resolution`);
      }
      return parts.join(" · ");
    }
    case "unavailable":
      return "Accounts unavailable";
    case "no_eligible_account":
      return "No eligible account";
    case "access_denied":
      return "Provider access denied";
    case "invalid_route":
      return "Invalid route";
    case "continuation_rejected":
      return "Continuation rejected";
    case "rejected":
      return "Routing rejected";
  }
}

// Use the historical decision even when the saved profile has changed.
export function routingSummary(value: unknown) {
  const ctx = jsonRecord(value);
  if (!ctx) return;
  const mode = stringField(ctx, "mode");
  const profile = stringField(ctx, "profile_id");
  const route = stringField(ctx, "route_id") ?? stringField(ctx, "route");
  const attempt = numberField(ctx, "attempt");
  const policy = [
    mode && `Mode ${mode}`,
    profile && `Profile ${profile}`,
    route && `Route ${route}`,
    attempt !== undefined &&
      Number.isSafeInteger(attempt) &&
      attempt >= 0 &&
      `Attempt ${attempt + 1}`,
  ]
    .filter(Boolean)
    .join(" · ");
  const decision = describeDecision(ctx.routing);
  if (!policy && !decision) return;
  return { policy, decision };
}
