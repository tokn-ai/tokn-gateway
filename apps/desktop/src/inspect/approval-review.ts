import { html, nothing } from "lit";
import { icon } from "./icons";
import type { ApprovalReview } from "./types";

// An HTTP success says nothing about the decision in the response.
export function approvalDecision(outcome: ApprovalReview["outcome"]) {
  if (outcome === "allow") return { label: "Allowed", tone: "success" };
  if (outcome === "deny") return { label: "Denied", tone: "error" };
  return { label: "Decision unknown", tone: "neutral" };
}

export function renderApprovalReview(review: ApprovalReview = {}) {
  const decision = approvalDecision(review.outcome);
  return html`<section class="approval-review" aria-label="Approval review">
    <header>
      <h3>${icon("shield")} Reviewed action</h3>
      <span class="status ${decision.tone}">${decision.label}</span>
      ${review.risk_level ? html`<span>Risk <strong>${review.risk_level}</strong></span>` : nothing}
      ${review.user_authorization ? html`<span>User authorization <strong>${review.user_authorization}</strong></span>` : nothing}
    </header>
    ${
      review.action
        ? html`<pre>${review.action}</pre>`
        : html`<p>No reviewed action was recorded.</p>`
    }
    ${review.justification ? html`<p><strong>Justification</strong> ${review.justification}</p>` : nothing}
    ${review.rationale ? html`<p><strong>Rationale</strong> ${review.rationale}</p>` : nothing}
    ${
      review.truncated
        ? html`<small
            >Review shortened. See Payloads for the recorded details.</small
          >`
        : nothing
    }
  </section>`;
}
