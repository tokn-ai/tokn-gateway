import { html, nothing } from "lit";
import {
  displayPath,
  formatMilliseconds,
  formatTimestamp,
  jsonRecord,
  numberField,
  recordedModel,
  stringField,
} from "./format";
import { icon } from "./icons";
import {
  buildLlmRequestOverview,
  cacheReadPercent,
  requestKind,
  type LlmUsage,
} from "./llm-request";
import { imageOperation, imageOperationLabel } from "../lib/llm-endpoint";
import type { ImageLabels } from "../lib/image-indicators";
import { requestIdentity } from "./detail-tabs";
import {
  classificationSourceLabel,
  readRequestClassification,
} from "./request-classification";
import type { RequestDetail, TimezoneMode } from "./types";
import "./payload-panel";

export function payloadUrl(
  day: string,
  request_id: string,
  row_id: string,
  field: string,
) {
  const params = new URLSearchParams({ day, request_id, row_id, field });
  return `/api/request-payload?${params}`;
}

function statusCode(status: number | undefined) {
  if (status === undefined)
    return html`<span class="muted-status">No status</span>`;
  const tone = status >= 400 ? "error" : status >= 300 ? "warning" : "success";
  return html`<span class="status ${tone}">${status}</span>`;
}

const steps = [
  { field: "inbound_req", title: "Client request", side: "client" },
  { field: "outbound_req", title: "Provider request", side: "provider" },
  { field: "outbound_resp", title: "Provider response", side: "provider" },
  { field: "inbound_resp", title: "Client response", side: "client" },
] as const;

export function renderPayloads(
  { request, day, row_id }: RequestDetail,
  request_id: string,
) {
  return html`<div class="payload-flow">
    ${steps.map(({ field, title, side }) => {
      const response = field.endsWith("_resp");
      const method = stringField(request, `${field}_method`);
      const url = stringField(request, `${field}_url`);
      const status =
        numberField(request, `${field}_status`) ??
        (field === "inbound_resp" ? numberField(request, "status") : undefined);
      return html` <section
        class="payload-group"
        id="payload-${field}"
        aria-label=${title}
        tabindex="-1"
      >
        <div class="payload-group-heading">
          <span class="step-icon">${icon(side, 17)}</span>
          <h3>${title}</h3>
          ${
            response
              ? statusCode(status)
              : html`<code
                  >${method ?? ""} ${url ? displayPath(url) : "—"}</code
                >`
          }
        </div>
        <div class="payload-parts">
          ${["headers", "body"].map((part) => {
            const key = `${field}_${part}`;
            return html`<payload-panel
              .label=${part === "headers" ? "Headers" : "Body"}
              .value=${request[key]}
              .load_url=${payloadUrl(day, request_id, row_id, key)}
              .is_headers=${part === "headers"}
            ></payload-panel>`;
          })}
        </div>
      </section>`;
    })}
  </div>`;
}

function renderUsage(usage: LlmUsage) {
  const percent = cacheReadPercent(usage);
  const counts = [
    ["Total", usage.total_tokens],
    ["Input", usage.input_tokens],
    ["Output", usage.output_tokens],
    ["Cache read", usage.cache_read_tokens],
    ["Cache write", usage.cache_write_tokens],
    ["Reasoning", usage.reasoning_tokens],
    ...[
      ["Image input", usage.input_image_tokens],
      ["Text input", usage.input_text_tokens],
      ["Image output", usage.output_image_tokens],
      ["Text output", usage.output_text_tokens],
    ].filter(([, value]) => value !== undefined),
  ] as const;
  return html` <section class="metadata-usage" aria-label="Token usage">
    <header class="section-heading">
      <h3>Token usage</h3>
      ${percent === undefined ? nothing : html`<span>${percent.toFixed(1)}% of input cached</span>`}
    </header>
    <dl class="token-counts">
      ${counts.map(
        ([label, value]) =>
          html`<div>
            <dt>${label}</dt>
            <dd>${value?.toLocaleString() ?? "—"}</dd>
          </div>`,
      )}
    </dl>
  </section>`;
}

export function renderMetadata(
  { request, day }: RequestDetail,
  timezone: TimezoneMode,
  images: ImageLabels,
) {
  const overview = buildLlmRequestOverview(request);
  const kind = requestKind(request);
  const classification =
    overview?.request_classification ?? readRequestClassification(request);
  const ts = numberField(request, "ts");
  const stream = overview?.stream ?? jsonRecord(request.params_json)?.stream;
  const fields: [string, string | undefined][] = [
    [
      "Timestamp",
      ts === undefined
        ? undefined
        : formatTimestamp(ts, timezone) + (timezone === "utc" ? " UTC" : ""),
    ],
    ["Storage day", day],
    ["Provider", stringField(request, "provider_id")],
    ["Model", recordedModel(stringField(request, "model"))],
    ["Account", stringField(request, "account_id")],
    ["Endpoint", stringField(request, "endpoint")],
  ];
  if (overview) {
    const pipeline = [overview.pipeline, overview.mode]
      .filter(Boolean)
      .join(" · ");
    if (pipeline) fields.push(["Pipeline", pipeline]);
    const identity = requestIdentity(kind);
    const image = imageOperation(kind);
    if (identity) {
      fields.push(["Operation", identity.label]);
    } else if (image) {
      fields.push(["Operation", imageOperationLabel(image)]);
    } else if (overview.usage.kind) {
      fields.push(["Usage type", overview.usage.kind]);
    }
  }
  if (classification)
    fields.push(
      ["Purpose", "Compaction"],
      ["Detection source", classificationSourceLabel(classification.source)],
    );
  if (images.input)
    fields.push([
      "Image input",
      images.input === "Image input" ? "Present" : images.input,
    ]);
  if (images.generation && !imageOperation(kind))
    fields.push(["Output", images.generation]);
  return html` <div class="request-metadata">
    <section aria-label="Request details">
      <header class="section-heading">
        <h3>Request details</h3>
        ${
          typeof stream === "boolean"
            ? html`<span
                >${stream ? "Streaming" : "Buffered"}
                ${stream && overview?.streamed_ms !== undefined ? ` · ${formatMilliseconds(overview.streamed_ms)}` : nothing}</span
              >`
            : nothing
        }
      </header>
      ${
        overview
          ? html` <div class="metadata-route" aria-label="Model request route">
              <div>
                ${icon("client")} <strong>Client</strong>
                <code
                  >${overview.client_method}
                  ${displayPath(overview.client_url)}</code
                >
                ${statusCode(overview.client_status)}
              </div>
              <div>
                ${icon("provider")} <strong>Provider</strong>
                <code
                  >${overview.provider_method}
                  ${overview.provider_url ? displayPath(overview.provider_url) : "—"}</code
                >
                ${statusCode(overview.provider_status)}
              </div>
            </div>`
          : nothing
      }
      <dl class="metadata-fields">
        ${fields.map(
          ([label, value]) =>
            html`<div>
              <dt>${label}</dt>
              <dd>${value ?? "—"}</dd>
            </div>`,
        )}
      </dl>
    </section>
    ${overview && ((kind !== "transcription" && kind !== "web") || request.usage_json) ? renderUsage(overview.usage) : nothing}
    <section aria-label="Raw data">
      <header class="section-heading"><h3>Raw data</h3></header>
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
          label="Usage"
          .value=${request.usage_json}
        ></payload-panel>
        <payload-panel
          label="Request record"
          .value=${request}
          .redact_record_headers=${true}
        ></payload-panel>
      </div>
    </section>
  </div>`;
}
