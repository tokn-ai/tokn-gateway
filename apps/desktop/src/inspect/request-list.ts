import { LitElement, html, nothing } from "lit";
import {
  formatTimestamp,
  recordedModel,
  requestKey,
  requestOutcome,
  requestPath,
} from "./format";
import type { RequestSummary, TimezoneMode } from "./types";
import {
  classificationLabel,
  classificationSourceLabel,
} from "./request-classification";
import { imageOperationLabel } from "../lib/llm-endpoint";
import { requestKind } from "./llm-request";
import { icon } from "./icons";

export class RequestList extends LitElement {
  static properties = {
    requests: { attribute: false },
    selected_key: { type: String },
    timezone: { type: String },
  };

  declare requests: RequestSummary[];
  declare selected_key: string | undefined;
  declare timezone: TimezoneMode;

  createRenderRoot() {
    return this;
  }

  private selectRequest(request: RequestSummary) {
    this.dispatchEvent(
      new CustomEvent<RequestSummary>("request-select", {
        detail: request,
        bubbles: true,
        composed: true,
      }),
    );
  }

  render() {
    const requests = this.requests ?? [];
    return html`
      <ul class="request-list" aria-label="Requests">
        ${requests.map((request) => {
          const outcome = requestOutcome(request);
          const selected = this.selected_key === requestKey(request);
          const route = [request.inbound_req_method, requestPath(request)]
            .filter(Boolean)
            .join(" ");
          const kind = requestKind({
            endpoint: request.endpoint,
            model: request.model,
            provider_id: request.provider_id,
            inbound_req_url: request.inbound_req_url,
          });
          const transcription = kind === "transcription";
          const title = transcription
            ? "Transcription"
            : recordedModel(request.model);
          const operation =
            kind === "http" || kind === "conversation" || transcription
              ? undefined
              : kind;
          const context =
            [request.provider_id, request.account_id]
              .filter(Boolean)
              .join(" · ") || (title ? route : request.request_id);
          return html`
            <li>
              <button
                type="button"
                class="request-row ${selected ? "selected" : ""}"
                data-tone=${outcome.tone}
                data-request-key=${requestKey(request)}
                aria-current=${selected ? "true" : "false"}
                @click=${() => this.selectRequest(request)}
              >
                <span
                  class="request-title"
                  title=${title ? `${title} · ${route}` : route}
                  >${transcription ? icon("microphone", 14) : nothing}${title || route}</span
                >
                <time
                  class="row-time"
                  datetime=${new Date(request.ts).toISOString()}
                  title=${formatTimestamp(request.ts, this.timezone)}
                  >${formatTimestamp(request.ts, this.timezone, true)}</time
                >
                <span class="row-context">
                  ${operation ? html`<span class="request-classification-badge">${imageOperationLabel(operation)}</span>` : nothing}
                  ${
                    !operation && request.request_classification
                      ? html`<span
                          class="request-classification-badge"
                          title=${classificationSourceLabel(request.request_classification.source)}
                          >${classificationLabel(request.request_classification)}</span
                        >`
                      : nothing
                  }
                  <span title=${context}>${context}</span>
                </span>
                <span class="status ${outcome.tone}" title=${outcome.title}>
                  ${outcome.label}
                </span>
              </button>
            </li>
          `;
        })}
      </ul>
    `;
  }
}

customElements.define("request-list", RequestList);
