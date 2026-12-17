import { html, LitElement, nothing, type PropertyValues } from "lit";
import { keyed } from "lit/directives/keyed.js";
import { isAbortError, readLlmItem } from "./api";
import { icon } from "./icons";
import { imageSource } from "./image-source";
import { jsonRecord, stringField } from "./format";

export type GalleryItem = { label: string; caption?: string } & (
  { load_url: string } | { value: unknown }
);

// Only the selected item in each gallery crosses the native bridge.
// Conversation images already belong to an explicitly expanded message.
class ImageGallery extends LitElement {
  static properties = {
    items: { attribute: false },
    position: { state: true },
    preview: { state: true },
    dimensions: { state: true },
    revised_prompt: { state: true },
    retryable: { state: true },
    enlarged: { state: true },
  };

  declare items: GalleryItem[];
  declare position: number;
  declare preview?: ReturnType<typeof imageSource>;
  declare dimensions?: string;
  declare revised_prompt?: string;
  declare retryable: boolean;
  declare enlarged: boolean;
  private controller?: AbortController;

  constructor() {
    super();
    this.items = [];
    this.position = 0;
  }

  createRenderRoot() {
    return this;
  }

  disconnectedCallback() {
    this.controller?.abort();
    super.disconnectedCallback();
  }

  protected willUpdate(changed: PropertyValues<this>) {
    if (changed.has("items")) {
      this.position = 0;
      this.enlarged = false;
    }
    if (changed.has("items") || changed.has("position")) void this.load();
  }

  private async load() {
    this.controller?.abort();
    this.preview = undefined;
    this.dimensions = undefined;
    this.revised_prompt = undefined;
    this.retryable = false;
    const item = this.items[this.position];
    if (!item) return;
    if ("value" in item) {
      this.preview = imageSource(item.value);
      return;
    }
    const controller = new AbortController();
    this.controller = controller;
    try {
      const value = await readLlmItem(item.load_url, controller.signal);
      if (controller.signal.aborted || item !== this.items[this.position])
        return;
      this.preview = imageSource(value);
      if (typeof value === "object") {
        this.revised_prompt = stringField(
          jsonRecord(value) ?? {},
          "revised_prompt",
        );
      }
    } catch (error) {
      if (controller.signal.aborted || isAbortError(error)) return;
      this.preview = { reason: "Could not load the saved image." };
      this.retryable = true;
    }
  }

  private async enlarge() {
    this.enlarged = true;
    await this.updateComplete;
    if (this.isConnected) this.querySelector("dialog")?.showModal();
  }

  private move(step: -1 | 1, button: HTMLButtonElement) {
    const next = this.position + step;
    const last = this.items.length - 1;
    if (next < 0 || next > last) return;
    // At either end the clicked button becomes disabled. Keep focus in
    // this gallery so the opposite arrow key still works in WebKit.
    const target =
      next === 0 || next === last
        ? button.closest<HTMLElement>(".image-frame")
        : button;
    target?.focus({ preventScroll: true });
    this.position = next;
  }

  private onArrow(event: KeyboardEvent) {
    if (
      this.items.length < 2 ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey
    )
      return;
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    event.stopPropagation();
    const previous = event.key === "ArrowLeft";
    (event.currentTarget as HTMLElement)
      .querySelector<HTMLButtonElement>(
        previous ? ".image-previous" : ".image-next",
      )
      ?.click();
  }

  private renderNavigation() {
    if (this.items.length < 2) return nothing;
    return html`
      <button
        type="button"
        class="image-step image-previous"
        ?disabled=${this.position === 0}
        aria-label="Previous image"
        title="Previous image (←)"
        @click=${(event: MouseEvent) => this.move(-1, event.currentTarget as HTMLButtonElement)}
      >
        <span class="chevron-left" aria-hidden="true"></span>
      </button>
      <button
        type="button"
        class="image-step image-next"
        ?disabled=${this.position === this.items.length - 1}
        aria-label="Next image"
        title="Next image (→)"
        @click=${(event: MouseEvent) => this.move(1, event.currentTarget as HTMLButtonElement)}
      >
        <span class="chevron-right" aria-hidden="true"></span>
      </button>
    `;
  }

  private renderImage(label: string, enlarged = false) {
    if (!this.preview) {
      return html`<div class="image-stage" role="status">
        <span class="spinner" aria-hidden="true"></span>Loading image…
      </div>`;
    }
    if ("reason" in this.preview) {
      return html`<div class="image-stage" role="status">
        <span>${this.preview.reason}</span>
        ${this.retryable ? html`<button type="button" class="secondary-button" @click=${this.load}>Retry</button>` : nothing}
      </div>`;
    }
    const { src } = this.preview;
    if (enlarged) return html`<img src=${src} alt=${label} />`;
    return html`
      <button
        type="button"
        class="image-stage"
        @click=${this.enlarge}
        aria-label=${`Enlarge ${label}`}
      >
        <img
          src=${src}
          alt=${label}
          decoding="async"
          @load=${(event: Event) => {
            const img = event.currentTarget as HTMLImageElement;
            if (img.isConnected)
              this.dimensions = `${img.naturalWidth} × ${img.naturalHeight}`;
          }}
          @error=${(event: Event) => {
            if ((event.currentTarget as HTMLImageElement).isConnected)
              this.preview = {
                reason: "The saved image could not be decoded.",
              };
          }}
        />
        <span class="image-expand">${icon("expand")}</span>
      </button>
    `;
  }

  private renderDialog(item: GalleryItem) {
    if (!this.enlarged) return nothing;
    return html`<dialog
      class="image-dialog"
      aria-label=${item.label}
      @keydown=${this.onArrow}
      @close=${() => {
        this.enlarged = false;
        this.querySelector<HTMLButtonElement>(
          "button.image-stage, .image-step:enabled",
        )?.focus({ preventScroll: true });
      }}
      @click=${(event: Event) => {
        if (event.target === event.currentTarget)
          (event.currentTarget as HTMLDialogElement).close();
      }}
    >
      <header>
        <strong aria-live="polite">${item.label}</strong
        ><span>${this.dimensions}</span>
        <form method="dialog">
          <button class="icon-button" aria-label="Close preview" autofocus>
            ${icon("close", 20)}
          </button>
        </form>
      </header>
      <div class="image-frame" tabindex="-1">
        ${keyed(item, this.renderImage(item.label, true))}
        ${this.renderNavigation()}
      </div>
    </dialog>`;
  }

  render() {
    const item = this.items[this.position];
    if (!item) return nothing;
    const caption = this.revised_prompt ?? item.caption;
    return html`
      <div class="image-heading">
        ${
          this.items.length > 1
            ? html`<select
                aria-label=${`Select image · ${item.label}`}
                @change=${(event: Event) => {
                  this.position = (
                    event.currentTarget as HTMLSelectElement
                  ).selectedIndex;
                }}
              >
                ${this.items.map(({ label }, i) => html`<option .selected=${this.position === i}>${label}</option>`)}
              </select>`
            : html`<h3>${item.label}</h3>`
        }
        <span>${this.dimensions}</span>
      </div>
      <div
        class="image-frame"
        role="group"
        tabindex="-1"
        aria-label=${item.label}
        @keydown=${this.onArrow}
      >
        ${this.items.length > 1 ? html`<span class="visually-hidden" aria-live="polite">${item.label}</span>` : nothing}
        ${keyed(item, this.renderImage(item.label))} ${this.renderNavigation()}
      </div>
      ${this.renderDialog(item)}
      ${
        caption
          ? html`<details class="revised-prompt">
              <summary>Revised prompt</summary>
              <p>${caption}</p>
            </details>`
          : nothing
      }
    `;
  }
}

customElements.define("image-gallery", ImageGallery);
