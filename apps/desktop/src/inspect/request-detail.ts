import { LitElement, html, nothing, type PropertyValues } from "lit";
import { keyed } from "lit/directives/keyed.js";
import { detailTabs, requestProtocol } from "./detail-tabs";
import { payloadUrl, renderMetadata, renderPayloads } from "./request-sections";
import "./llm-request-overview";
import "./transcription-detail";
import "./web-search-detail";
import {
  displayPath,
  formatMilliseconds,
  formatTimestamp,
  jsonRecord,
  numberField,
  recordedModel,
  requestOutcome,
  stringField,
} from "./format";
import type {
  DetailTab,
  LoadState,
  RequestDetail,
  RequestSummary,
  TimezoneMode,
} from "./types";
import { icon, renderImageIndicators, type IconName } from "./icons";
import {
  detailImageLabels,
  requestKind,
  tokenSummary,
  type RequestKind,
} from "./llm-request";
import type { ImageLabels } from "../lib/image-indicators";

const reason: Record<string, string> = {
  400: "Bad request",
  401: "Unauthorized",
  403: "Forbidden",
  404: "Not found",
  408: "Request timeout",
  413: "Content too large",
  429: "Too many requests",
  500: "Internal server error",
  502: "Bad gateway",
  503: "Service unavailable",
  504: "Gateway timeout",
};

function displayValue(value: unknown): string {
  if (value === null || value === undefined || value === "") {
    return "—";
  }
  if (typeof value === "boolean") {
    return value ? "Yes" : "No";
  }
  return String(value);
}

function nestedValue(
  request: Record<string, unknown>,
  container: string,
  field: string,
): unknown {
  return jsonRecord(request[container])?.[field] ?? request[field];
}

function statusTone(status: number | undefined): string {
  if (status === undefined) {
    return "neutral";
  }
  if (status >= 400) {
    return "error";
  }
  if (status >= 300) {
    return "warning";
  }
  return "success";
}

export class RequestDetailView extends LitElement {
  static properties = {
    detail: { attribute: false },
    summary: { attribute: false },
    state: { type: String },
    error_message: { type: String },
    active_tab: { type: String },
    timezone: { type: String },
  };

  declare detail: RequestDetail | undefined;
  declare summary: RequestSummary | undefined;
  declare state: LoadState;
  declare error_message: string | undefined;
  declare active_tab: DetailTab;
  declare timezone: TimezoneMode;

  private response_target?: "inbound_resp" | "outbound_resp";
  private generation_detail?: RequestDetail;

  // Some hosted image calls only appear in the already decoded response.
  // Tie the result to this capture, including across retries and tab changes.
  private recordGeneration = (detail: RequestDetail) => {
    if (detail !== this.detail || detail === this.generation_detail) return;
    this.generation_detail = detail;
    this.requestUpdate();
  };

  createRenderRoot() {
    return this;
  }

  private openSession(session_id: string) {
    this.dispatchEvent(
      new CustomEvent<string>("open-session", {
        detail: session_id,
        bubbles: true,
        composed: true,
      }),
    );
  }

  private retry() {
    this.dispatchEvent(
      new CustomEvent("detail-retry", { bubbles: true, composed: true }),
    );
  }

  private close() {
    this.dispatchEvent(
      new CustomEvent("detail-close", { bubbles: true, composed: true }),
    );
  }

  private selectTab(tab: DetailTab) {
    this.dispatchEvent(
      new CustomEvent<DetailTab>("detail-tab-change", {
        detail: tab,
        bubbles: true,
        composed: true,
      }),
    );
  }

  private tabKeydown(event: KeyboardEvent) {
    const buttons = [...this.querySelectorAll<HTMLButtonElement>("[role=tab]")];
    const current = buttons.findIndex(
      (button) => button.getAttribute("aria-selected") === "true",
    );
    let next: number;
    switch (event.key) {
      case "ArrowRight":
        next = (current + 1) % buttons.length;
        break;
      case "ArrowLeft":
        next = (current - 1 + buttons.length) % buttons.length;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = buttons.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    buttons[next]?.focus();
    buttons[next]?.click();
  }

  private inspectResponse(provider: boolean) {
    this.response_target = provider ? "outbound_resp" : "inbound_resp";
    if (this.active_tab === "payloads") void this.focusResponse();
    else this.selectTab("payloads");
  }

  private async focusResponse() {
    const target = this.querySelector<HTMLElement>(
      `#payload-${this.response_target}`,
    );
    this.response_target = undefined;
    const pane = this.closest(".detail-pane");
    if (!target || !pane) return;
    // Wait for all four groups to lay out before positioning the response.
    await Promise.all(
      [...this.querySelectorAll<LitElement>("payload-panel")].map(
        (panel) => panel.updateComplete,
      ),
    );
    if (!target.isConnected) return;
    target.focus({ preventScroll: true });
    pane.scrollTop +=
      target.getBoundingClientRect().top -
      pane.getBoundingClientRect().top -
      parseFloat(getComputedStyle(pane).scrollPaddingTop);
  }

  protected updated(changed: PropertyValues<this>) {
    if (!changed.has("active_tab")) return;
    if (this.response_target) {
      void this.focusResponse();
      return;
    }
    // A long conversation may be scrolled well below the first item in
    // the next tab. Keep the sticky tab bar in place when moving between them.
    const pane = this.closest(".detail-pane");
    const panel = this.querySelector(".detail-tab-panel");
    const tabs = this.querySelector(".detail-tabs");
    if (pane && panel && tabs) {
      pane.scrollTop -= Math.max(
        0,
        tabs.getBoundingClientRect().bottom - panel.getBoundingClientRect().top,
      );
    }
  }

  private renderHttpOverview(request: Record<string, unknown>) {
    const metadata = [
      ["Endpoint", request.endpoint],
      ["Streaming", nestedValue(request, "params_json", "stream")],
      ["Provider", request.provider_id ?? this.summary?.provider_id],
      ["Account", request.account_id ?? this.summary?.account_id],
    ];
    const inbound_status = numberField(request, "inbound_resp_status");
    const outbound_status = numberField(request, "outbound_resp_status");
    const final_status = numberField(request, "status");
    return html`
      <section class="flow-grid" aria-label="Request flow">
        <div>
          <span>Client request</span>
          <strong>${stringField(request, "inbound_req_method") ?? "—"}</strong>
        </div>
        <span class="flow-arrow" aria-hidden="true">→</span>
        <div>
          <span>Provider response</span>
          <strong class="status-text ${statusTone(outbound_status)}"
            >${displayValue(outbound_status)}</strong
          >
        </div>
        <span class="flow-arrow" aria-hidden="true">→</span>
        <div>
          <span>Client response</span>
          <strong
            class="status-text ${statusTone(inbound_status ?? final_status)}"
          >
            ${displayValue(inbound_status ?? final_status)}
          </strong>
        </div>
      </section>
      <dl class="metadata-grid">
        ${metadata.map(
          ([label, value]) => html`
            <div>
              <dt>${label}</dt>
              <dd title=${displayValue(value)}>${displayValue(value)}</dd>
            </div>
          `,
        )}
      </dl>
    `;
  }

  private renderTab(
    detail: RequestDetail,
    request_id: string,
    kind: RequestKind,
    failed: boolean,
    images: ImageLabels,
  ) {
    switch (this.active_tab) {
      case "payloads":
        return renderPayloads(detail, request_id);
      case "metadata":
        return renderMetadata(detail, this.timezone, images);
      default:
        if (kind === "web") {
          const { day, row_id } = detail;
          return keyed(
            detail,
            html`<web-search-detail
              .web_actions=${this.summary?.web_actions}
              .request_url=${payloadUrl(day, request_id, row_id, "inbound_req_body")}
              .response_url=${payloadUrl(day, request_id, row_id, "inbound_resp_body")}
            ></web-search-detail>`,
          );
        }
        if (kind === "transcription") {
          const params = new URLSearchParams({
            day: detail.day,
            request_id,
            row_id: detail.row_id,
          });
          // Replacing a selection or refreshing a capture stops its playback.
          return keyed(
            detail,
            html`<transcription-detail
              .params=${params.toString()}
              .failed=${failed}
            ></transcription-detail>`,
          );
        }
        return kind !== "http"
          ? html` <llm-request-overview
              .kind=${kind}
              .request_detail=${detail}
              .on_generation=${this.recordGeneration}
              .tab=${this.active_tab}
              .request_id=${request_id}
            ></llm-request-overview>`
          : this.renderHttpOverview(detail.request);
    }
  }

  private renderSummary(request: Record<string, unknown>, kind: RequestKind) {
    const elapsed = nestedValue(request, "ctx_json", "latency_ms");
    const first = nestedValue(request, "ctx_json", "latency_header_ms");
    const metrics: [IconName, string, string][] = [
      [
        "time",
        kind === "transcription" ? "Request latency" : "Duration",
        formatMilliseconds(typeof elapsed === "number" ? elapsed : undefined),
      ],
      [
        "first",
        "First response",
        formatMilliseconds(typeof first === "number" ? first : undefined),
      ],
    ];
    for (const [label, count] of tokenSummary(request)) {
      const symbol =
        label === "Input tokens"
          ? "input"
          : label === "Output tokens"
            ? "output"
            : "tokens";
      metrics.push([symbol, label, count?.toLocaleString() ?? "—"]);
    }
    return html`
      <dl class="request-summary" aria-label="Request metrics">
        ${metrics.map(
          ([symbol, label, value]) => html`
            <div>
              <dt>${icon(symbol, 15)} ${label}</dt>
              <dd>${value}</dd>
            </div>
          `,
        )}
      </dl>
    `;
  }

  render() {
    if (!this.detail) {
      if (this.state === "loading" || this.state === "error") {
        const failed = this.state === "error";
        return html`
          <section
            class=${failed ? "detail-state error-state" : "detail-state"}
            role=${failed ? "alert" : "status"}
          >
            <button
              type="button"
              class="secondary-button request-back"
              @click=${this.close}
            >
              ← Requests
            </button>
            ${
              failed
                ? html`
                    <strong>Request detail could not be loaded</strong>
                    <p>${this.error_message}</p>
                    <button
                      type="button"
                      class="primary-button"
                      @click=${this.retry}
                    >
                      Retry
                    </button>
                  `
                : html`
                    <span class="spinner" aria-hidden="true"></span>
                    <p>Loading request detail…</p>
                  `
            }
          </section>
        `;
      }
      return html`<section class="detail-state idle-state">
        <span class="detail-mark request-mark" aria-hidden="true"></span>
        <strong>Select a request</strong>
        <p>See its route, headers, and bodies.</p>
      </section>`;
    }

    const request = this.detail.request;
    const request_id =
      stringField(request, "request_id") ??
      this.summary?.request_id ??
      "unknown id";
    const session_id =
      stringField(request, "session_id") ??
      this.summary?.session_id ??
      undefined;
    const method =
      stringField(request, "inbound_req_method") ??
      this.summary?.inbound_req_method ??
      "REQUEST";
    const endpoint = stringField(request, "endpoint") ?? this.summary?.endpoint;
    const inbound_req_url =
      stringField(request, "inbound_req_url") ?? this.summary?.inbound_req_url;
    const path = `${method} ${displayPath(inbound_req_url ?? endpoint)}`;
    const error =
      stringField(request, "request_error") ??
      this.summary?.request_error ??
      null;
    const outcome = requestOutcome({
      request_error: error,
      status: numberField(request, "status") ?? this.summary?.status ?? null,
      inbound_resp_status:
        numberField(request, "inbound_resp_status") ??
        this.summary?.inbound_resp_status ??
        null,
      outbound_resp_status:
        numberField(request, "outbound_resp_status") ??
        this.summary?.outbound_resp_status ??
        null,
    });
    const timestamp = numberField(request, "ts") ?? this.summary?.ts;
    const model =
      recordedModel(stringField(request, "model")?.trim()) ??
      recordedModel(this.summary?.model?.trim());
    const provider =
      stringField(request, "provider_id") ?? this.summary?.provider_id;
    const account =
      stringField(request, "account_id") ?? this.summary?.account_id;
    const kind = requestKind(request);
    const images = detailImageLabels(
      request,
      kind,
      this.generation_detail === this.detail,
    );
    const provider_status =
      numberField(request, "outbound_resp_status") ??
      this.summary?.outbound_resp_status;
    const failed = outcome.tone === "error";
    const provider_failed = provider_status != null && provider_status >= 400;
    const protocol = requestProtocol(kind, {
      endpoint,
      inbound_req_url,
      outbound_req_url: stringField(request, "outbound_req_url"),
      protocol:
        this.summary?.protocol ??
        stringField(jsonRecord(request.usage_json) ?? {}, "kind"),
      web_actions: this.summary?.web_actions,
    });
    const title = model ?? protocol ?? path;
    const failure_title = reason[outcome.label] ?? "Request failed";
    const failure_message =
      error ||
      (provider_failed
        ? `The provider returned HTTP ${provider_status}.`
        : outcome.label === "ERR"
          ? "An error was recorded without a response status."
          : `The gateway recorded HTTP ${outcome.label}.`);
    return html`
      <section class="detail-content request-reader">
        <header class="exchange-header">
          <button
            type="button"
            class="mobile-back-button request-back"
            @click=${this.close}
          >
            ← Requests
          </button>
          <div class="detail-outcome">
            <h2 title=${title}>${title}</h2>
            ${renderImageIndicators(images, 18)}
            <span class="status ${outcome.tone}" title=${outcome.title}
              >${outcome.label}</span
            >
          </div>
          <div class="detail-actions">
            ${
              session_id
                ? html` <button
                    type="button"
                    class="session-link"
                    aria-label="Open session"
                    title="Open session"
                    @click=${() => this.openSession(session_id)}
                  >
                    ${icon("session")} <span>Open session</span>
                  </button>`
                : nothing
            }
            <button
              type="button"
              class="icon-button"
              aria-label="Refresh request detail"
              title="Refresh request detail"
              @click=${this.retry}
            >
              ${icon("refresh", 17)}
            </button>
            <button
              type="button"
              class="icon-button close-request"
              aria-label="Close request detail"
              title="Close request detail"
              @click=${this.close}
            >
              ${icon("close", 18)}
            </button>
          </div>
          <div class="exchange-meta">
            ${model && protocol ? html`<strong class="exchange-protocol" title=${protocol}>${protocol}</strong>` : nothing}
            ${provider ? html`<strong title=${`Provider · ${provider}`}>${provider}</strong>` : nothing}
            ${account ? html`<strong title=${`Account · ${account}`}>${account}</strong>` : nothing}
            ${model || protocol ? html`<code title=${path}>${path}</code>` : nothing}
            ${timestamp !== undefined ? html`<time>${formatTimestamp(timestamp, this.timezone)}${this.timezone === "utc" ? " UTC" : ""}</time>` : nothing}
            <span class="exchange-id" title=${request_id}>${request_id}</span>
          </div>
          ${this.renderSummary(request, kind)}
        </header>
        ${
          this.state === "loading"
            ? html`<div class="inline-state" role="status">
                <span class="spinner" aria-hidden="true"></span>Refreshing
                detail…
              </div>`
            : nothing
        }
        ${
          this.state === "error"
            ? html`
                <div class="inline-error" role="alert">
                  <span>${this.error_message}</span>
                  <button type="button" @click=${this.retry}>Retry</button>
                </div>
              `
            : nothing
        }
        ${
          failed
            ? html` <section class="request-error" aria-label="Request error">
                ${icon("alert", 18)}
                <div>
                  <h3>${failure_title}</h3>
                  <p>${failure_message}</p>
                </div>
                <button
                  type="button"
                  @click=${() => this.inspectResponse(provider_failed)}
                >
                  ${provider_failed ? "Inspect provider response" : "Inspect client response"}
                  <span aria-hidden="true">→</span>
                </button>
              </section>`
            : nothing
        }
        <div
          class="detail-tabs"
          role="tablist"
          aria-label="Request detail sections"
          @keydown=${this.tabKeydown}
        >
          ${detailTabs(kind).map(
            (tab) => html`
              <button
                id="request-tab-${tab.id}"
                type="button"
                role="tab"
                aria-selected=${String(this.active_tab === tab.id)}
                aria-controls="request-panel-${tab.id}"
                tabindex=${this.active_tab === tab.id ? "0" : "-1"}
                @click=${() => this.selectTab(tab.id)}
              >
                ${icon(tab.icon)} ${tab.label}
              </button>
            `,
          )}
        </div>
        <section
          id="request-panel-${this.active_tab}"
          class="detail-tab-panel"
          role="tabpanel"
          aria-labelledby="request-tab-${this.active_tab}"
          tabindex="0"
        >
          ${this.renderTab(this.detail, request_id, kind, failed, images)}
        </section>
      </section>
    `;
  }
}

customElements.define("request-detail-view", RequestDetailView);
