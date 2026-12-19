import { html, nothing } from "lit";
import type { ImageOperation } from "../lib/llm-endpoint";
import { stringField } from "./format";
import "./image-gallery";
import type { GalleryItem } from "./image-gallery";
import type {
  ImageRequestSummary,
  ImageSettings,
  LlmRequestContentSummary,
} from "./types";

const fields = [
  ["model", "Model"],
  ["size", "Size"],
  ["quality", "Quality"],
  ["output_format", "Format"],
  ["background", "Background"],
] as const;

function display(field: keyof ImageSettings, value: string) {
  if (field === "size") return value.replace(/^(\d+)[xX](\d+)$/, "$1 × $2");
  if (field === "output_format") return value.toUpperCase();
  return value;
}

function settings(
  request: ImageSettings,
  response?: ImageSettings,
  count?: number,
) {
  const rows = fields.flatMap(([field, label]) => {
    const asked = request[field];
    const actual = response?.[field];
    const value = actual ?? asked;
    if (!value) return [];
    return [
      html`<div>
        <dt>${label}</dt>
        <dd>
          ${display(field, value)}
          ${actual && asked && actual !== asked ? html`<small>Requested ${display(field, asked)}</small>` : nothing}
        </dd>
      </div>`,
    ];
  });
  if (count !== undefined)
    rows.push(
      html`<div>
        <dt>Requested images</dt>
        <dd>${count}</dd>
      </div>`,
    );
  return rows.length ? html`<dl class="image-settings">${rows}</dl>` : nothing;
}

// Hosted generation can use a different model from the outer conversation.
export function renderImageSettings(value: Record<string, unknown>) {
  const options: ImageSettings = {};
  for (const [field] of fields) options[field] = stringField(value, field);
  return settings(options);
}

function renderUsage(usage: ImageRequestSummary["usage"]) {
  if (!usage) return nothing;
  const rows = [
    [
      "Input",
      usage.input_image_tokens,
      usage.input_text_tokens,
      usage.input_tokens,
    ],
    [
      "Output",
      usage.output_image_tokens,
      usage.output_text_tokens,
      usage.output_tokens,
    ],
  ] as const;
  const breakdown = rows.some(
    ([, image, text]) => image != null || text != null,
  );
  const totals = rows.some(([, , , total]) => total != null);
  if (!breakdown && !totals && usage.total_tokens == null) return nothing;
  return html`
    <section class="image-usage">
      <header class="section-heading">
        <h3>Token usage</h3>
        ${usage.total_tokens != null ? html`<span>${usage.total_tokens.toLocaleString()} total</span>` : nothing}
      </header>
      ${
        breakdown || totals
          ? html`<table aria-label="Image token usage">
              <thead>
                <tr>
                  <th scope="col">Direction</th>
                  ${
                    breakdown
                      ? html`<th scope="col">Image</th>
                          <th scope="col">Text</th>`
                      : nothing
                  }
                  ${totals ? html`<th scope="col">Total</th>` : nothing}
                </tr>
              </thead>
              <tbody>
                ${rows.map(
                  ([label, image, text, total]) =>
                    html`<tr>
                      <th scope="row">${label}</th>
                      ${
                        breakdown
                          ? html`<td>${image?.toLocaleString() ?? "—"}</td>
                              <td>${text?.toLocaleString() ?? "—"}</td>`
                          : nothing
                      }
                      ${totals ? html`<td>${total?.toLocaleString() ?? "—"}</td>` : nothing}
                    </tr>`,
                )}
              </tbody>
            </table>`
          : nothing
      }
    </section>
  `;
}

function gallery(items: GalleryItem[], label: string) {
  return items.length
    ? html`<image-gallery .items=${items}></image-gallery>`
    : html`<div>
        <div class="image-heading"><h3>${label}</h3></div>
        <div class="image-stage">
          No ${label.toLowerCase()} image was recorded.
        </div>
      </div>`;
}

export function renderImageRequest(
  { messages, image_request }: LlmRequestContentSummary,
  operation: ImageOperation,
  recorded_usage: ImageRequestSummary["usage"],
  itemUrl: (index: number) => string,
) {
  const group = (kind: string, label: string): GalleryItem[] => {
    const items = messages.filter((item) => item.kind === kind);
    return items.map((item, index) => ({
      label:
        items.length === 1 ? label : `${label} ${index + 1} of ${items.length}`,
      load_url: itemUrl(item.index),
      caption:
        kind === "image_output" ? (item.preview ?? undefined) : undefined,
    }));
  };
  const sources = [
    ...group("image_input", "Source"),
    ...group("image_mask", "Mask"),
  ];
  const results = group("image_output", "Result");
  const prompt = image_request?.prompt;
  return html`
    <section class="image-request" aria-label="Image request">
      ${
        prompt
          ? html`<div class="image-prompt">
              <h3>Prompt</h3>
              ${
                prompt.length > 300 || prompt.split("\n", 5).length > 4
                  ? html`<details>
                      <summary>
                        <span
                          >${prompt.slice(0, 240).trimEnd()}${prompt.length > 240 ? "…" : ""}</span
                        >
                        <strong>Show full prompt</strong>
                        <strong>Collapse prompt</strong>
                      </summary>
                      <p>${prompt}</p>
                    </details>`
                  : html`<p>${prompt}</p>`
              }
              ${image_request.prompt_truncated ? html`<small>Prompt shortened. See Payloads for the full request.</small>` : nothing}
            </div>`
          : nothing
      }
      <div class="image-comparison">
        ${sources.length || operation !== "images_generations" ? gallery(sources, "Source") : nothing}
        ${gallery(results, "Result")}
      </div>
      ${image_request ? settings(image_request, image_request.response, image_request.n) : nothing}
      ${renderUsage({ ...recorded_usage, ...image_request?.usage })}
    </section>
  `;
}
