import { LitElement, html, nothing } from "lit";
import type { PropertyValues } from "lit";
import { readInspector, isAbortError } from "./api";
import "./llm-expandable-item";
import { splitExchange } from "./exchange";
import { icon } from "./icons";
import type {
  LlmRequestContentSummary,
  LlmMessageSummary,
  LoadState,
  DetailTab,
} from "./types";

export class LlmRequestOverview extends LitElement {
  static properties = {
    tab: { type: String },
    day: { type: String },
    request_id: { type: String },
    row_id: { type: String },
    content_state: { type: String, state: true },
    history_open: { type: Boolean, state: true },
    content_summary: { attribute: false, state: true },
    content_error: { type: String, state: true },
  };

  declare tab: DetailTab;
  declare day: string;
  declare request_id: string;
  declare row_id: string;
  declare content_state: LoadState;
  declare history_open: boolean;
  declare content_summary: LlmRequestContentSummary | undefined;
  declare content_error: string | undefined;

  private content_controller: AbortController | undefined;

  constructor() {
    super();
    this.tab = "overview";
    this.day = "";
    this.request_id = "";
    this.row_id = "";
    this.content_state = "idle";
    this.history_open = false;
  }

  createRenderRoot() {
    return this;
  }

  disconnectedCallback() {
    this.content_controller?.abort();
    super.disconnectedCallback();
  }

  protected updated(changed_properties: PropertyValues<this>) {
    if (
      changed_properties.has("day") ||
      changed_properties.has("request_id") ||
      changed_properties.has("row_id")
    ) {
      void this.loadContentSummary();
    }
  }

  private async loadContentSummary() {
    if (!this.day || !this.request_id || !this.row_id) {
      return;
    }
    const identity = `${this.day}:${this.request_id}:${this.row_id}`;
    this.content_controller?.abort();
    const controller = new AbortController();
    this.content_controller = controller;
    this.history_open = false;
    this.content_summary = undefined;
    this.content_state = "loading";
    this.content_error = undefined;
    try {
      const params = new URLSearchParams({
        day: this.day,
        request_id: this.request_id,
        row_id: this.row_id,
      });
      const summary = await readInspector<LlmRequestContentSummary>(
        `/api/request-llm-summary?${params}`,
        controller.signal,
      );
      if (
        this.content_controller !== controller ||
        identity !== `${this.day}:${this.request_id}:${this.row_id}`
      ) {
        return;
      }
      this.content_summary = summary;
      this.content_state = "ready";
    } catch (error) {
      if (this.content_controller !== controller || isAbortError(error)) {
        return;
      }
      this.content_state = "error";
      this.content_error =
        error instanceof Error
          ? error.message
          : "Unable to load messages and tools";
    } finally {
      if (this.content_controller === controller) {
        this.content_controller = undefined;
      }
    }
  }

  private itemUrl(endpoint: string, index: number): string {
    const params = new URLSearchParams({
      day: this.day,
      request_id: this.request_id,
      row_id: this.row_id,
      index: String(index),
    });
    return `${endpoint}?${params}`;
  }

  private renderMessage(message: LlmMessageSummary) {
    return html`<llm-expandable-item
      .message=${message}
      .load_url=${this.itemUrl("/api/request-llm-message", message.index)}
    ></llm-expandable-item>`;
  }

  private async toggleHistory(event: Event) {
    const history = event.currentTarget as HTMLDetailsElement;
    this.history_open = history.open;
    await this.updateComplete;
    const pane = history.closest(".detail-pane");
    if (!pane) return;
    if (!history.open) {
      pane.scrollTop = 0;
      return;
    }
    // Start at the boundary with the latest exchange. Older inputs are
    // immediately above it, even if the request contains thousands of items.
    const boundary = history.getBoundingClientRect().bottom;
    const target = pane.getBoundingClientRect().top + pane.clientHeight * 0.75;
    pane.scrollTop += Math.max(0, boundary - target);
  }

  render() {
    if (this.content_state === "idle" || this.content_state === "loading") {
      return html`
        <section class="llm-content-state" aria-live="polite">
          <span class="spinner" aria-hidden="true"></span>
          <span>Loading messages and tools…</span>
        </section>
      `;
    }
    if (this.content_state === "error") {
      return html`
        <section class="llm-content-state error-state" role="alert">
          <div>
            <strong>Messages and tools could not be loaded</strong
            ><span>${this.content_error}</span>
          </div>
          <button type="button" @click=${() => void this.loadContentSummary()}>
            Retry
          </button>
        </section>
      `;
    }
    const summary = this.content_summary;
    if (!summary) {
      return nothing;
    }
    return html`
      ${summary.warning ? html`<p class="llm-content-warning">${summary.warning}</p>` : nothing}
      ${this.tab === "tools" ? this.renderTools(summary) : this.renderConversation(summary)}
    `;
  }

  private renderConversation(summary: LlmRequestContentSummary) {
    const { earlier, current } = splitExchange(summary.messages);
    return html`
      <section class="llm-content-panel" aria-label="Conversation">
        ${
          earlier.length
            ? html` <details
                class="earlier-messages"
                .open=${this.history_open}
                @toggle=${this.toggleHistory}
              >
                <summary>
                  ${icon("history")} ${earlier.length.toLocaleString()} earlier
                  ${earlier.length === 1 ? "message" : "messages"}
                  ${this.history_open ? html`<span>Back to latest</span>` : nothing}
                  ${icon("down", 14)}
                </summary>
                ${
                  this.history_open
                    ? html` <div
                        class="llm-message-list"
                        aria-label="Earlier messages"
                      >
                        ${earlier.map((message) => this.renderMessage(message))}
                      </div>`
                    : nothing
                }
              </details>`
            : nothing
        }
        <div class="llm-message-list" aria-label="Latest exchange">
          ${
            current.length
              ? current.map((message) => this.renderMessage(message))
              : html`<p class="llm-content-empty">
                  No conversation was recorded for this request.
                </p>`
          }
        </div>
      </section>
    `;
  }

  private renderTools({ tool_definitions }: LlmRequestContentSummary) {
    const groups = tool_definitions.filter(
      (tool) => tool.kind === "namespace",
    ).length;
    const count = tool_definitions.length - groups;
    const totals = [
      groups &&
        `${groups.toLocaleString()} ${groups === 1 ? "group" : "groups"}`,
      count && `${count.toLocaleString()} ${count === 1 ? "tool" : "tools"}`,
    ]
      .filter(Boolean)
      .join(" · ");
    return html`
      <section class="llm-tools" aria-label="Tool definitions">
        <header class="section-heading">
          <h3>Tool definitions</h3>
          <span>${totals}</span>
        </header>
        ${
          tool_definitions.length
            ? tool_definitions.map(
                (tool) =>
                  html` <llm-expandable-item
                    .tool=${tool}
                    .load_url=${this.itemUrl("/api/request-llm-tool-definition", tool.index)}
                  ></llm-expandable-item>`,
              )
            : html`<p class="llm-content-empty">
                No tools were recorded for this request.
              </p>`
        }
      </section>
    `;
  }
}

customElements.define("llm-request-overview", LlmRequestOverview);
