import { LitElement, html, nothing } from "lit";
import {
  formatTimestamp,
  recordedModel,
  requestKey,
  requestOutcome,
  requestPath,
} from "./format";
import type { RequestSummary, TimezoneMode } from "./types";
import { classificationSourceLabel } from "./request-classification";
import { imageOperation } from "../lib/llm-endpoint";
import { imageLabels } from "../lib/image-indicators";
import { requestIdentity, requestProtocol } from "./detail-tabs";
import { requestKind } from "./llm-request";
import { icon, renderImageIndicators } from "./icons";
import { webActionSummary } from "./web-search";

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
            usage_json: { kind: request.protocol },
          });
          const model = recordedModel(request.model?.trim());
          const protocol = requestProtocol(kind, request);
          const image = imageOperation(kind);
          const symbol = requestIdentity(kind)?.icon;
          const classification =
            request.request_classification?.purpose === "compaction"
              ? request.request_classification
              : undefined;
          // Compact already names the purpose. Keep a separate badge for
          // compaction detected on ordinary Messages or Responses requests.
          const compact = protocol === "Compact";
          const badge = compact ? undefined : classification;
          const images = imageLabels(request, {
            operation: image,
            compaction: compact || !!classification,
          });
          const endpoint = protocol ?? route;
          const endpoint_title = [
            protocol,
            compact &&
              classification &&
              classificationSourceLabel(classification.source),
            webActionSummary(request.web_actions),
            route,
          ]
            .filter(Boolean)
            .join(" · ");
          const endpoint_label = html`${symbol ? icon(symbol, 14) : nothing}${endpoint}`;
          const { provider_id, account_id } = request;
          const fallback = protocol ? route : request.request_id;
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
                <span class="request-title">
                  <span title=${model ?? endpoint_title}
                    >${model ?? endpoint_label}</span
                  >
                  ${renderImageIndicators(images)}
                </span>
                <time
                  class="row-time"
                  datetime=${new Date(request.ts).toISOString()}
                  title=${formatTimestamp(request.ts, this.timezone)}
                  >${formatTimestamp(request.ts, this.timezone, true)}</time
                >
                ${
                  model || badge
                    ? html` <span class="request-protocol">
                        ${
                          model
                            ? html`<span
                                class=${image || compact ? "request-classification-badge" : nothing}
                                title=${endpoint_title}
                                >${endpoint_label}</span
                              >`
                            : nothing
                        }
                        ${
                          badge
                            ? html`<span
                                class="request-classification-badge"
                                title=${classificationSourceLabel(badge.source)}
                                >Compaction</span
                              >`
                            : nothing
                        }
                      </span>`
                    : nothing
                }
                <span class="row-context">
                  ${provider_id ? html`<span title=${`Provider · ${provider_id}`}>${provider_id}</span>` : nothing}
                  ${provider_id && account_id ? html`<span aria-hidden="true">·</span>` : nothing}
                  ${account_id ? html`<span title=${`Account · ${account_id}`}>${account_id}</span>` : nothing}
                  ${!provider_id && !account_id ? html`<span title=${fallback}>${fallback}</span>` : nothing}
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
