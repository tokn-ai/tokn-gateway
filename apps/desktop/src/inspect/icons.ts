import { html } from "lit";
import type { ImageLabels } from "../lib/image-indicators";

const paths = {
  shield: "M12 2 4 5v6c0 5 3.5 8.5 8 11 4.5-2.5 8-6 8-11V5Z",
  globe:
    "M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM2 12h20M12 2c-5 5-5 15 0 20 5-5 5-15 0-20Z",
  microphone:
    "M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0ZM5 10v2a7 7 0 0 0 14 0v-2M12 19v3",
  waveform: "M2 10v4m4-8v12m4-16v20m4-14v8m4-11v14m4-9v4",
  image:
    "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM3 17l5-5 3 3 5-6 5 6M10 8a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0Z",
  imagePlus:
    "M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7M3 17l5-5 3 3 4-4 6 6M10 8a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0ZM19 2v6m-3-3h6",
  expand: "M9 3H3v6m12-6h6v6M3 15v6h6m6 0h6v-6",
  person:
    "M4 20v-1a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v1 M16 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
  assistant:
    "M10 3c1 6 2 8 8 9-6 1-7 3-8 9-1-6-2-8-8-9 6-1 7-3 8-9Z M19 2v6m-3-3h6",
  call: "m5 6 6 6-6 6m8 0h6",
  result: "M20 5v6a4 4 0 0 1-4 4H4m5-5-5 5 5 5",
  group:
    "M3 19V5a2 2 0 0 1 2-2h4l3 3h7a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2ZM3 10h18",
  tools:
    "M15 5a6 6 0 0 0-7 7l-5 5a2.8 2.8 0 0 0 4 4l5-5a6 6 0 0 0 7-7l-4 3-3-3 3-4Z",
  system: "M3 7h5m4 0h9M3 17h9m4 0h5M8 4v6h4V4ZM12 14v6h4v-6Z",
  history: "M3 5v5h5m-5 0a9 9 0 1 1 1 7M12 7v6l3 2",
  down: "m6 9 6 6 6-6",
  session:
    "M6 8v8m0-2h7a5 5 0 0 0 5-5V8M9 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM9 19a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM21 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  refresh: "M20 4v6h-6m6 0a8.5 8.5 0 1 0-.5 6",
  close: "M6 6l12 12M6 18 18 6",
  conversation:
    "M21 14a3 3 0 0 1-3 3H9l-6 4V6a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3ZM8 8h8m-8 4h5",
  client: "M4 4h16v12H4zM2 20h20",
  provider: "M7 18a5 5 0 1 1-.5-10A7 7 0 0 1 20 10a4.2 4.2 0 0 1-1.5 8Z",
  payloads: "M3 7h18l-5-5m5 15H3l5 5M21 7l-5 5M3 17l5-5",
  metadata: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 11v5M12 7v.25",
  raw: "M9 3H8a2 2 0 0 0-2 2v4a3 3 0 0 1-3 3 3 3 0 0 1 3 3v4a2 2 0 0 0 2 2h1m6-18h1a2 2 0 0 1 2 2v4a3 3 0 0 0 3 3 3 3 0 0 0-3 3v4a2 2 0 0 1-2 2h-1",
  overview: "M3 4h18v16H3zM3 9h18M10 9v11",
  time: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 7v5l3 2",
  first: "M2 12h5l3-8 4 16 3-8h5",
  input: "M12 4v16m-6-6 6 6 6-6",
  output: "M12 20V4m-6 6 6-6 6 6",
  tokens: "m12 3 10 5-10 5L2 8ZM2 12l10 5 10-5M2 16l10 5 10-5",
  alert: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 7v6m0 3v.1",
};

export type IconName = keyof typeof paths;

export function imageIndicator(
  name: "image" | "imagePlus",
  title: string,
  size = 15,
) {
  return html`<span
    class="image-indicator"
    role="img"
    aria-label=${title}
    title=${title}
    >${icon(name, size)}</span
  >`;
}

export function renderImageIndicators(
  { input, generation }: ImageLabels,
  size = 15,
) {
  return html`${input && imageIndicator("image", input, size)}
  ${generation && imageIndicator("imagePlus", generation, size)}`;
}

export function icon(name: IconName, size = 16) {
  return html`<svg
    aria-hidden="true"
    width=${size}
    height=${size}
    viewBox="0 0 24 24"
    stroke="currentColor"
    stroke-width="1.75"
    stroke-linecap="round"
    stroke-linejoin="round"
    fill="none"
  >
    <path d=${paths[name]}></path>
  </svg>`;
}
