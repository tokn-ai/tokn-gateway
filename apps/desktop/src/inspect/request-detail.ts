import { LitElement, html, nothing } from "lit";
import "./payload-panel";
import "./llm-request-overview";
import "./web-search-detail";
import {
  displayPath,
  formatMilliseconds,
  formatTimestamp,
  jsonRecord,
  numberField,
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
import { isCodexWebSearchEndpoint } from "./web-search";
import { icon, type IconName } from "./icons";
import { isLlmRequest, tokenSummary } from "./llm-request";
import {
  classificationSourceLabel,
  readRequestClassification,
} from "./request-classification";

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

const DETAIL_TABS: { id: DetailTab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "client", label: "Client" },
  { id: "provider", label: "Provider" },
  { id: "raw", label: "Raw" },
];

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

function payloadUrl(
  day: string,
  request_id: string,
  row_id: string,
  field: string,
): string {
  const params = new URLSearchParams({ day, request_id, row_id, field });
  return `/api/request-payload?${params.toString()}`;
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
    const current_index = DETAIL_TABS.findIndex(
      (tab) => tab.id === this.active_tab,
    );
    let next_index: number | undefined;
    if (event.key === "ArrowRight") {
      next_index = (current_index + 1) % DETAIL_TABS.length;
    } else if (event.key === "ArrowLeft") {
      next_index =
        (current_index - 1 + DETAIL_TABS.length) % DETAIL_TABS.length;
    } else if (event.key === "Home") {
      next_index = 0;
    } else if (event.key === "End") {
      next_index = DETAIL_TABS.length - 1;
    }
    if (next_index === undefined) {
      return;
    }
    event.preventDefault();
    const tab = DETAIL_TABS[next_index];
    this.selectTab(tab.id);
    const buttons = this.querySelectorAll<HTMLButtonElement>("[role=tab]");
    buttons[next_index]?.focus();
  }

  private renderOverview(request: Record<string, unknown>) {
    if (isLlmRequest(request) && this.detail) {
      return html`
        <llm-request-overview
          .request=${request}
          .day=${this.detail.day}
          .request_id=${stringField(request, "request_id") ?? this.summary?.request_id ?? ""}
          .row_id=${this.detail.row_id}
          .timezone=${this.timezone}
        ></llm-request-overview>
      `;
    }

    const ts = numberField(request, "ts");
    const stream = nestedValue(request, "params_json", "stream");
    const classification = readRequestClassification(request);
    const metadata = [
      [
        "Timestamp",
        ts === undefined ? undefined : formatTimestamp(ts, this.timezone),
      ],
      ["Storage day", this.detail?.day],
      ["Endpoint", request.endpoint],
      ["Streaming", stream],
      ["Provider", request.provider_id ?? this.summary?.provider_id],
      ["Account", request.account_id ?? this.summary?.account_id],
    ];
    if (classification) {
      metadata.push(
        ["Purpose", "Compaction"],
        ["Detection source", classificationSourceLabel(classification.source)],
      );
    }
    const inbound_status = numberField(request, "inbound_resp_status");
    const outbound_status = numberField(request, "outbound_resp_status");
    const final_status = numberField(request, "status");
    const request_id =
      stringField(request, "request_id") ?? this.summary?.request_id;
    const row_id = this.detail?.row_id;
    const endpoint =
      stringField(request, "inbound_req_url") ??
      stringField(request, "endpoint");
    const search_detail =
      this.detail && request_id && row_id && isCodexWebSearchEndpoint(endpoint)
        ? html`
            <web-search-detail
              .request_url=${payloadUrl(this.detail.day, request_id, row_id, "inbound_req_body")}
              .response_url=${payloadUrl(this.detail.day, request_id, row_id, "inbound_resp_body")}
            ></web-search-detail>
          `
        : nothing;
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
      ${search_detail}
      <div class="payload-stack">
        <payload-panel
          label="Usage"
          .value=${request.usage_json}
        ></payload-panel>
      </div>
    `;
  }

  private renderRaw(request: Record<string, unknown>) {
    return html`
      <p class="raw-note">
        Open Client or Provider to load request and response headers and bodies.
      </p>
      <div class="payload-stack">
        <payload-panel
          label="Request parameters"
          .value=${request.params_json}
        ></payload-panel>
        <payload-panel
          label="Request context"
          .value=${request.ctx_json}
        ></payload-panel>
        <payload-panel
          label="Persisted overview record"
          .value=${request}
          .redact_record_headers=${true}
        ></payload-panel>
      </div>
    `;
  }

  private renderClient(
    request: Record<string, unknown>,
    day: string,
    request_id: string,
    row_id: string,
  ) {
    return html`
      <section class="payload-group">
        <div class="payload-group-heading">
          <div>
            <span class="direction-label">Incoming</span>
            <h3>Client request</h3>
          </div>
          <span
            >${stringField(request, "inbound_req_method") ?? "—"}
            ${displayPath(stringField(request, "inbound_req_url"))}</span
          >
        </div>
        <payload-panel
          label="Request headers"
          .value=${request.inbound_req_headers}
          .load_url=${payloadUrl(day, request_id, row_id, "inbound_req_headers")}
          .is_headers=${true}
        ></payload-panel>
        <payload-panel
          label="Request body"
          .value=${request.inbound_req_body}
          .load_url=${payloadUrl(day, request_id, row_id, "inbound_req_body")}
        ></payload-panel>
      </section>
      <section class="payload-group">
        <div class="payload-group-heading">
          <div>
            <span class="direction-label">Outgoing</span>
            <h3>Client response</h3>
          </div>
          <span
            >Status
            ${displayValue(request.inbound_resp_status ?? request.status)}</span
          >
        </div>
        <payload-panel
          label="Response headers"
          .value=${request.inbound_resp_headers}
          .load_url=${payloadUrl(day, request_id, row_id, "inbound_resp_headers")}
          .is_headers=${true}
        ></payload-panel>
        <payload-panel
          label="Response body"
          .value=${request.inbound_resp_body}
          .load_url=${payloadUrl(day, request_id, row_id, "inbound_resp_body")}
        ></payload-panel>
      </section>
    `;
  }

  private renderProvider(
    request: Record<string, unknown>,
    day: string,
    request_id: string,
    row_id: string,
  ) {
    return html`
      <section class="payload-group">
        <div class="payload-group-heading">
          <div>
            <span class="direction-label">Outgoing</span>
            <h3>Provider request</h3>
          </div>
          <span
            >${stringField(request, "outbound_req_method") ?? "—"}
            ${displayPath(stringField(request, "outbound_req_url"))}</span
          >
        </div>
        <payload-panel
          label="Request headers"
          .value=${request.outbound_req_headers}
          .load_url=${payloadUrl(day, request_id, row_id, "outbound_req_headers")}
          .is_headers=${true}
        ></payload-panel>
        <payload-panel
          label="Request body"
          .value=${request.outbound_req_body}
          .load_url=${payloadUrl(day, request_id, row_id, "outbound_req_body")}
        ></payload-panel>
      </section>
      <section class="payload-group">
        <div class="payload-group-heading">
          <div>
            <span class="direction-label">Incoming</span>
            <h3>Provider response</h3>
          </div>
          <span>Status ${displayValue(request.outbound_resp_status)}</span>
        </div>
        <payload-panel
          label="Response headers"
          .value=${request.outbound_resp_headers}
          .load_url=${payloadUrl(day, request_id, row_id, "outbound_resp_headers")}
          .is_headers=${true}
        ></payload-panel>
        <payload-panel
          label="Response body"
          .value=${request.outbound_resp_body}
          .load_url=${payloadUrl(day, request_id, row_id, "outbound_resp_body")}
        ></payload-panel>
      </section>
    `;
  }

  private renderTab(
    request: Record<string, unknown>,
    day: string,
    request_id: string,
    row_id: string,
  ) {
    switch (this.active_tab) {
      case "client":
        return this.renderClient(request, day, request_id, row_id);
      case "provider":
        return this.renderProvider(request, day, request_id, row_id);
      case "raw":
        return this.renderRaw(request);
      default:
        return this.renderOverview(request);
    }
  }

  private renderSummary(request: Record<string, unknown>) {
    const elapsed = nestedValue(request, "ctx_json", "latency_ms");
    const first = nestedValue(request, "ctx_json", "latency_header_ms");
    const metrics: [IconName, string, string][] = [
      [
        "time",
        "Duration",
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
    const endpoint = displayPath(
      stringField(request, "inbound_req_url") ??
        this.summary?.inbound_req_url ??
        stringField(request, "endpoint"),
    );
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
    const raw_model = stringField(request, "model") ?? this.summary?.model;
    const model = raw_model && raw_model !== "unknown" ? raw_model : undefined;
    const provider =
      stringField(request, "provider_id") ?? this.summary?.provider_id;
    const account =
      stringField(request, "account_id") ?? this.summary?.account_id;
    const route = [provider, account].filter(Boolean).join(" / ");
    const llm = isLlmRequest(request);
    const provider_status =
      numberField(request, "outbound_resp_status") ??
      this.summary?.outbound_resp_status;
    const failed = outcome.tone === "error";
    const provider_failed = provider_status != null && provider_status >= 400;
    const title = model || `${method} ${endpoint}`;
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
            <h2>${title}</h2>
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
            ${route ? html`<strong title=${route}>${route}</strong>` : nothing}
            ${model ? html`<code title=${`${method} ${endpoint}`}>${method} ${endpoint}</code>` : nothing}
            ${timestamp !== undefined ? html`<time>${formatTimestamp(timestamp, this.timezone)}${this.timezone === "utc" ? " UTC" : ""}</time>` : nothing}
            <span class="exchange-id" title=${request_id}>${request_id}</span>
          </div>
          ${this.renderSummary(request)}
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
                  @click=${() => this.selectTab(provider_failed ? "provider" : "client")}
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
          ${DETAIL_TABS.map(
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
                ${icon(tab.id === "overview" && llm ? "conversation" : tab.id)}
                ${tab.id === "overview" && llm ? "Conversation" : tab.label}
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
          ${this.renderTab(request, this.detail.day, request_id, this.detail.row_id)}
        </section>
      </section>
    `;
  }
}

customElements.define("request-detail-view", RequestDetailView);
