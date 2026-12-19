import { html, nothing } from "lit";
import {
  formatTimestamp,
  recordedModel,
  requestOutcome,
  requestPath,
} from "./format";
import { loadedRequestSummary } from "./request-timeline";
import type { RequestSummary, TimezoneMode } from "./types";

export function renderRequestSnapshot(
  requests: readonly RequestSummary[],
  timezone: TimezoneMode,
  open: (request: RequestSummary) => void,
) {
  const { latest_error, models } = loadedRequestSummary(requests);
  const target = latest_error ?? requests[0];
  if (!target) return nothing;
  const outcome = requestOutcome(target);
  const route = [target.inbound_req_method, requestPath(target)]
    .filter(Boolean)
    .join(" ");
  const context = [
    recordedModel(target.model),
    target.provider_id,
    target.account_id,
  ]
    .filter(Boolean)
    .join(" · ");
  return html`
    <section class="request-snapshot">
      <header>
        <h2>Request summary</h2>
        <span>Loaded requests only</span>
      </header>
      <button
        type="button"
        class="snapshot-jump ${latest_error ? "failure" : ""}"
        @click=${() => open(target)}
      >
        <span class="snapshot-label">
          ${latest_error ? "Latest error" : "Latest request"}
          <time title=${formatTimestamp(target.ts, timezone)}
            >${formatTimestamp(target.ts, timezone, true)}</time
          >
        </span>
        <span class="snapshot-route">
          <span class="status ${outcome.tone}" title=${outcome.title}
            >${outcome.label}</span
          >
          <strong title=${route}>${route}</strong>
        </span>
        <span class="snapshot-context" title=${context}
          >${context || target.request_id}</span
        >
        <span class="snapshot-open"
          >Inspect <span aria-hidden="true">→</span></span
        >
      </button>
      <h3>Requests by model</h3>
      <p>Choose a model to inspect its latest request.</p>
      <ul>
        ${models.map(({ count, latest }) => {
          const name = recordedModel(latest.model) ?? "No model recorded";
          const share = count / requests.length;
          return html`<li>
            <button
              type="button"
              class="snapshot-model"
              title=${`Open latest request · ${name}`}
              @click=${() => open(latest)}
            >
              <strong>${name}</strong>
              <span class="snapshot-track"
                ><span style="width:${share * 100}%"></span
              ></span>
              <span>${count.toLocaleString()}</span>
              <span class="snapshot-share"
                >${share < 0.01 ? "<1%" : Math.round(share * 100) + "%"}</span
              >
              <span class="chevron-right" aria-hidden="true"></span>
            </button>
          </li>`;
        })}
      </ul>
    </section>
  `;
}
