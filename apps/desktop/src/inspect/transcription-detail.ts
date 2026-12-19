import { html, LitElement } from "lit";
import { formatBytes } from "../lib/format";
import { readInspector } from "./api";
import { formatMilliseconds } from "./format";
import { icon } from "./icons";
import { savedAudio, savedTranscript } from "./transcription";
import type { TranscriptionAudio, TranscriptionResult } from "./types";

type Transcript =
  { status: "loading" | "error" } | ReturnType<typeof savedTranscript>;

type Audio =
  | { status: "idle" | "loading" | "unavailable" | "error" }
  | {
      status: "ready";
      url: string;
      format: string;
      size: number;
      duration?: number;
    };

// RequestDetailView keys this element by the current capture. Neither the
// transcript nor a recording can cross a selection or detail refresh.
class TranscriptionDetail extends LitElement {
  static properties = {
    params: { attribute: false },
    failed: { type: Boolean },
    transcript: { state: true },
    audio: { state: true },
  };

  declare params: string;
  declare failed: boolean;
  declare transcript: Transcript;
  declare audio: Audio;
  private readonly capture = new AbortController();
  private audio_read?: AbortController;
  private readonly visibility = new ResizeObserver(() => {
    // The workspace keeps Investigate mounted when switching pages.
    if (!this.getClientRects().length) this.releaseAudio();
  });

  constructor() {
    super();
    this.transcript = { status: "loading" };
    this.audio = { status: "idle" };
  }

  createRenderRoot() {
    return this;
  }

  protected firstUpdated() {
    if (!this.failed) void this.readTranscript();
  }

  disconnectedCallback() {
    this.capture.abort();
    this.releaseAudio();
    super.disconnectedCallback();
  }

  private async readTranscript() {
    this.transcript = { status: "loading" };
    const { signal } = this.capture;
    try {
      const result = await readInspector<TranscriptionResult>(
        `/api/request-transcription?${this.params}`,
        signal,
      );
      if (!signal.aborted) this.transcript = savedTranscript(result);
    } catch {
      if (!signal.aborted) this.transcript = { status: "error" };
    }
  }

  private releaseAudio() {
    this.visibility.disconnect();
    this.audio_read?.abort();
    if (this.audio.status === "ready") {
      const player = this.querySelector("audio");
      player?.pause();
      player?.removeAttribute("src");
      player?.load();
      URL.revokeObjectURL(this.audio.url);
    }
    this.audio = { status: "idle" };
  }

  private async loadAudio() {
    this.releaseAudio();
    this.audio = { status: "loading" };
    this.visibility.observe(this);
    this.audio_read = new AbortController();
    const { signal } = this.audio_read;
    try {
      const result = await readInspector<TranscriptionAudio>(
        `/api/request-transcription-audio?${this.params}`,
        signal,
      );
      if (signal.aborted) return;
      const blob = savedAudio(result);
      this.audio = blob
        ? {
            status: "ready",
            url: URL.createObjectURL(blob),
            size: blob.size,
            format: blob.type === "audio/wav" ? "WAV" : "MP3",
          }
        : { status: "unavailable" };
    } catch {
      if (!signal.aborted) this.audio = { status: "error" };
    }
  }

  private onPlayerEvent(event: Event) {
    const player = event.currentTarget as HTMLAudioElement;
    if (this.audio.status !== "ready" || player.src !== this.audio.url) return;
    if (event.type === "error") {
      this.releaseAudio();
      this.audio = { status: "error" };
    } else if (Number.isFinite(player.duration)) {
      this.audio = { ...this.audio, duration: player.duration };
    }
  }

  private renderAudio() {
    const audio = this.audio;
    switch (audio.status) {
      case "idle":
        return html`<button
          type="button"
          class="secondary-button"
          @click=${this.loadAudio}
        >
          Load audio
        </button>`;
      case "loading":
        return html`<span role="status"
          ><span class="spinner" aria-hidden="true"></span> Loading audio…</span
        >`;
      case "unavailable":
        return html`<span role="status">No playable audio was saved.</span>`;
      case "error":
        return html`<div class="inline-error" role="alert">
          <span>Could not play the saved audio.</span>
          <button type="button" @click=${this.loadAudio}>Retry</button>
        </div>`;
      case "ready":
        return html`<span
            >${[
              audio.format,
              audio.duration !== undefined &&
                formatMilliseconds(audio.duration * 1000),
              formatBytes(audio.size),
            ]
              .filter(Boolean)
              .join(" · ")}</span
          >
          <audio
            aria-label="Saved input audio"
            src=${audio.url}
            controls
            preload="metadata"
            @loadedmetadata=${this.onPlayerEvent}
            @durationchange=${this.onPlayerEvent}
            @error=${this.onPlayerEvent}
          ></audio>`;
    }
  }

  private renderTranscript() {
    if (this.failed) return html`<p>Transcription failed.</p>`;
    switch (this.transcript.status) {
      case "loading":
        return html`<p role="status">
          <span class="spinner" aria-hidden="true"></span> Loading transcript…
        </p>`;
      case "error":
        return html`<div class="inline-error" role="alert">
          <span>Could not load the transcript.</span>
          <button type="button" @click=${this.readTranscript}>Retry</button>
        </div>`;
      case "unavailable":
        return html`<p>Transcript unavailable</p>`;
      case "empty":
        return html`<p>Empty transcript</p>`;
      case "ready":
        return html`<p
          class="transcript-text"
          dir="auto"
          .textContent=${this.transcript.text}
        ></p>`;
    }
  }

  render() {
    return html` <section class="transcription-audio" aria-label="Input audio">
        <h3>
          <span class="step-icon">${icon("waveform", 18)}</span> Input audio
        </h3>
        ${this.renderAudio()}
      </section>
      <section class="transcription-output" aria-label="Transcript">
        <header class="section-heading"><h3>Transcript</h3></header>
        ${this.renderTranscript()}
      </section>`;
  }
}

customElements.define("transcription-detail", TranscriptionDetail);
