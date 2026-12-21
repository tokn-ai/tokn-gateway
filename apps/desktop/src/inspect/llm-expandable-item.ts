import { LitElement, html, nothing } from "lit";
import type { PropertyValues } from "lit";
import { readLlmItem, isAbortError } from "./api";
import type {
  LlmMessageSummary,
  LlmToolDefinitionSummary,
  LoadState,
} from "./types";
import { jsonRecord, stringField } from "./format";
import { icon, imageIndicator } from "./icons";
import { imageCountLabel } from "../lib/image-indicators";
import { messageHeading, messageRole } from "./llm-request";
import { imageMessageText, messageText } from "./message-text";
import { messageImages } from "./image-source";
import { renderImageSettings } from "./image-request";
import { revealDetail } from "./reveal-detail";
import { readToolDefinition, type ToolDefinition } from "./tool-definition";
import "./payload-panel";

function formatBytes(value: number): string {
  if (value < 1_000) return `${value} B`;
  if (value < 1_000_000) return `${(value / 1_000).toFixed(1)} KB`;
  return `${(value / 1_000_000).toFixed(1)} MB`;
}

function renderParameters({ parameters, strict }: ToolDefinition) {
  return html`
    <div class="section-heading">
      <h4>Parameters</h4>
      ${strict === undefined ? nothing : html`<span>${strict ? "Strict" : "Non-strict"}</span>`}
    </div>
    ${
      parameters.length
        ? html`<dl class="tool-parameters">
            ${parameters.map(
              (param) => html`
                <div>
                  <dt>
                    <code>${param.name}</code>
                    <span>${param.type}</span>
                    ${param.required ? html`<strong>Required</strong>` : nothing}
                  </dt>
                  <dd>
                    ${param.description ? html`<p>${param.description}</p>` : nothing}
                    ${param.choices?.length ? html`<div class="tool-choices">${param.choices.map((choice) => html`<code>${choice}</code>`)}</div>` : nothing}
                  </dd>
                </div>
              `,
            )}
          </dl>`
        : html`<p class="no-parameters">No named parameters.</p>`
    }
  `;
}

function renderToolGroup(members: unknown[]) {
  if (!members.length)
    return html`<p class="no-parameters">This group has no tools.</p>`;
  return html` <section class="tool-members" aria-label="Tools in this group">
    ${members.map((value, index) => {
      const member = readToolDefinition(value);
      const name =
        member.name ??
        stringField(jsonRecord(value) ?? {}, "type") ??
        `Tool ${index + 1}`;
      return html`
        <details
          class="tool-member"
          @toggle=${(event: Event) => {
            const row = event.currentTarget as HTMLDetailsElement;
            if (row.open) revealDetail(row);
          }}
        >
          <summary>
            ${icon("tools", 15)}
            <code title=${name}>${name}</code>
            ${icon("down", 15)}
            ${member.description ? html`<span class="tool-preview">${member.description}</span>` : nothing}
          </summary>
          <div class="member-content">
            ${member.description ? html`<p>${member.description}</p>` : nothing}
            ${member.has_schema ? renderParameters(member) : nothing}
            <payload-panel
              label="Raw definition"
              .value=${value}
            ></payload-panel>
          </div>
        </details>
      `;
    })}
  </section>`;
}

export class LlmExpandableItem extends LitElement {
  static properties = {
    tool: { attribute: false },
    message: { attribute: false },
    load_url: { type: String },
    open: { type: Boolean, state: true },
    load_state: { type: String, state: true },
    value: { attribute: false, state: true },
    error_message: { type: String, state: true },
  };

  declare tool?: LlmToolDefinitionSummary;
  declare message?: LlmMessageSummary;
  declare load_url: string;
  declare open: boolean;
  declare load_state: LoadState;
  declare value: unknown;
  declare error_message: string | undefined;

  private load_controller: AbortController | undefined;

  constructor() {
    super();
    this.load_url = "";
    this.open = false;
    this.load_state = "idle";
  }

  createRenderRoot() {
    return this;
  }

  disconnectedCallback() {
    this.load_controller?.abort();
    super.disconnectedCallback();
  }

  protected willUpdate(changed_properties: PropertyValues<this>) {
    if (!changed_properties.has("load_url")) {
      return;
    }
    this.load_controller?.abort();
    this.load_controller = undefined;
    this.open = false;
    this.load_state = "idle";
    this.value = undefined;
    this.error_message = undefined;
  }

  private toggle(event: Event) {
    this.open = (event.currentTarget as HTMLDetailsElement).open;
    if (this.open && this.load_state === "idle") {
      void this.load();
    }
  }

  protected updated(changed: PropertyValues<this>) {
    if (
      this.open &&
      (changed.has("open") || changed.has("load_state")) &&
      (this.load_state === "ready" || this.load_state === "error")
    ) {
      revealDetail(this);
    }
  }

  private async load() {
    if (!this.load_url) {
      return;
    }
    const load_url = this.load_url;
    this.load_controller?.abort();
    const controller = new AbortController();
    this.load_controller = controller;
    this.load_state = "loading";
    this.error_message = undefined;
    try {
      const value = await readLlmItem(load_url, controller.signal);
      if (this.load_controller !== controller || this.load_url !== load_url) {
        return;
      }
      this.value = value;
      this.load_state = "ready";
    } catch (error) {
      if (this.load_controller !== controller || isAbortError(error)) {
        return;
      }
      this.load_state = "error";
      this.error_message =
        error instanceof Error ? error.message : "Unable to load item";
    } finally {
      if (this.load_controller === controller) {
        this.load_controller = undefined;
      }
    }
  }

  private renderState() {
    if (this.load_state === "loading") {
      return html`<div class="llm-item-loading" role="status">
        <span class="spinner" aria-hidden="true"></span>Loading
        ${this.tool ? "definition" : "full content"}…
      </div>`;
    }
    if (this.load_state === "error") {
      return html`<div class="llm-item-error" role="alert">
        <span>${this.error_message}</span>
        <button type="button" @click=${() => void this.load()}>Retry</button>
      </div>`;
    }
    return nothing;
  }

  private renderTool(tool: LlmToolDefinitionSummary) {
    const definition =
      this.open && this.load_state === "ready"
        ? readToolDefinition(this.value)
        : undefined;
    const description = definition?.description ?? tool.description;
    const name = definition?.name ?? tool.name;
    const group = tool.kind === "namespace";
    const count = definition?.members?.length;
    return html`
      <details
        class="tool-definition"
        ?open=${this.open}
        @toggle=${this.toggle}
      >
        <summary>
          <span class="tool-glyph">${icon(group ? "group" : "tools", 16)}</span>
          <span class="tool-heading">
            <code title=${name}>${name}</code>
            ${tool.kind && tool.kind !== name ? html`<span class="tool-kind" title=${tool.kind}>${tool.kind}</span>` : nothing}
          </span>
          ${count !== undefined ? html`<span class="schema-size">${count.toLocaleString()} ${count === 1 ? "tool" : "tools"}</span>` : tool.schema_bytes > 0 ? html`<span class="schema-size">${formatBytes(tool.schema_bytes)} schema</span>` : nothing}
          ${icon("down", 15)}
          ${!definition && description ? html`<span class="tool-preview">${description}</span>` : nothing}
        </summary>
        ${this.renderState()}
        ${
          definition
            ? html` <div class="tool-content">
                ${description ? html`<p>${description}</p>` : nothing}
                ${tool.kind === "image_generation" ? renderImageSettings(jsonRecord(this.value) ?? {}) : nothing}
                ${definition.has_schema ? renderParameters(definition) : nothing}
                ${definition.members ? renderToolGroup(definition.members) : nothing}
                <payload-panel
                  label=${group ? "Raw group" : "Raw definition"}
                  .value=${this.value}
                ></payload-panel>
              </div>`
            : nothing
        }
      </details>
    `;
  }

  render() {
    if (this.tool) return this.renderTool(this.tool);
    if (!this.message) return nothing;
    const { title, meta } = messageHeading(this.message);
    const glyph = messageRole(this.message);
    const ready = this.open && this.load_state === "ready";
    const images = ready ? messageImages(this.value) : [];
    const generated = this.message.kind === "image_generation_call";
    const text = !ready
      ? undefined
      : images.length
        ? imageMessageText(this.value)
        : messageText(this.value);
    const preview =
      this.message.preview ||
      (this.message.image_count ? "View image" : "Non-text content");
    return html`
      <details
        class="llm-expandable-item"
        data-kind=${glyph}
        ?open=${this.open}
        @toggle=${this.toggle}
      >
        <summary>
          <span class="speaker">${icon(glyph, 17)}</span>
          <span class="llm-expandable-heading">
            <strong title=${title || "Message"}>${title || "Message"}</strong>
            ${!generated && this.message.image_count ? imageIndicator("image", imageCountLabel(this.message.image_count)) : nothing}
            <small title=${meta}>${meta}</small>
          </span>
          <span class="llm-expandable-size"
            >${formatBytes(this.message.content_bytes)}</span
          >
          <span class="llm-expandable-chevron">${icon("down", 15)}</span>
          ${
            text === undefined && !images.length
              ? html`<span class="llm-expandable-preview">${preview}</span>`
              : nothing
          }
        </summary>
        <div class="llm-expandable-content">
          ${this.renderState()}
          ${
            ready
              ? images.length
                ? html`
                    ${text ? html`<div class="llm-message-text">${text}</div>` : nothing}
                    <image-gallery
                      .items=${images.map((value, index) => ({
                        value,
                        label: generated
                          ? "Result"
                          : images.length === 1
                            ? "Image"
                            : `Image ${index + 1} of ${images.length}`,
                      }))}
                    ></image-gallery>
                    ${generated ? renderImageSettings(jsonRecord(this.value) ?? {}) : nothing}
                    <payload-panel
                      label="Raw message"
                      .value=${this.value}
                    ></payload-panel>
                  `
                : text === undefined
                  ? html`<pre>${JSON.stringify(this.value, null, 2)}</pre>`
                  : html`
                      <div class="llm-message-text">${text}</div>
                      <details class="raw-message">
                        <summary>Raw message</summary>
                        <pre>${JSON.stringify(this.value, null, 2)}</pre>
                      </details>
                    `
              : nothing
          }
        </div>
      </details>
    `;
  }
}

customElements.define("llm-expandable-item", LlmExpandableItem);
