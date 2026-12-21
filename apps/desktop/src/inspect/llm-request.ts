import {
  imageOperation,
  isApprovalRequest,
  isLlmEndpoint,
  isTranscription,
  isWebRequest,
  type ImageOperation,
} from "../lib/llm-endpoint.js";
import { imageCountLabel, imageLabels } from "../lib/image-indicators.js";
import { jsonRecord, numberField, stringField } from "./format.js";
import { readRequestClassification } from "./request-classification.js";
import type { LlmMessageSummary, RequestClassification } from "./types.js";

const toolActions = new Map([
  ["custom_tool_call", "Tool call"],
  ["function_call", "Tool call"],
  ["tool_call", "Tool call"],
  ["computer_call", "Tool call"],
  ["custom_tool_call_output", "Tool result"],
  ["function_call_output", "Tool result"],
  ["computer_call_output", "Tool result"],
  ["tool_result", "Tool result"],
]);

export function messageRole({
  kind,
  role,
}: Pick<LlmMessageSummary, "kind" | "role">) {
  if (kind === "image_generation_call") return "imagePlus";
  const action = toolActions.get(kind);
  if (action === "Tool call") return "call";
  if (action === "Tool result" || role === "tool") return "result";
  if (role === "user") return "person";
  if (role === "assistant") return "assistant";
  return "system";
}

export function messageHeading({
  role,
  phase,
  kind,
  name,
  call_id,
  image_count,
}: Pick<
  LlmMessageSummary,
  "role" | "phase" | "kind" | "name" | "call_id" | "image_count"
>) {
  if (kind === "image_generation_call") {
    return {
      title: "Image generation",
      meta: phase === "input" ? "Input" : "Output",
    };
  }
  const action = toolActions.get(kind);
  const title = action && name ? `${action} · ${name}` : (action ?? role);
  const meta = [
    phase === "input" ? "Input" : phase === "output" ? "Output" : phase,
    !action && kind !== "message" && kind !== role && kind.replaceAll("_", " "),
    image_count && imageCountLabel(image_count),
    call_id && (call_id.length > 8 ? `…${call_id.slice(-8)}` : call_id),
  ]
    .filter(Boolean)
    .join(" · ");
  return { title, meta };
}

const LLM_PATH_SUFFIXES = [
  "/chat/completions",
  "/messages",
  "/responses",
  "/responses/compact",
];

export interface LlmUsage {
  kind: string | undefined;
  input_tokens: number | undefined;
  output_tokens: number | undefined;
  total_tokens: number | undefined;
  input_image_tokens?: number;
  input_text_tokens?: number;
  output_image_tokens?: number;
  output_text_tokens?: number;
  cache_read_tokens: number | undefined;
  cache_write_tokens: number | undefined;
  reasoning_tokens: number | undefined;
}

export interface LlmRequestOverviewModel {
  client_method: string | undefined;
  client_url: string | undefined;
  provider_method: string | undefined;
  provider_url: string | undefined;
  endpoint: string | undefined;
  provider_id: string | undefined;
  model: string | undefined;
  account_id: string | undefined;
  pipeline: string | undefined;
  mode: string | undefined;
  request_classification: RequestClassification | undefined;
  stream: boolean | undefined;
  client_status: number | undefined;
  provider_status: number | undefined;
  latency_ms: number | undefined;
  first_response_ms: number | undefined;
  streamed_ms: number | undefined;
  usage: LlmUsage;
}

function nonNegativeNumber(
  record: Record<string, unknown> | undefined,
  field: string,
): number | undefined {
  const value = record?.[field];
  return typeof value === "number" && Number.isFinite(value) && value >= 0
    ? value
    : undefined;
}

function endpointPath(value: unknown): string | undefined {
  if (typeof value !== "string" || value.length === 0) {
    return undefined;
  }
  try {
    return new URL(value, "http://localhost").pathname
      .toLowerCase()
      .replace(/\/+$/, "");
  } catch {
    return value.split(/[?#]/, 1)[0]?.toLowerCase().replace(/\/+$/, "");
  }
}

export type ContentRequestKind = "conversation" | "approval" | ImageOperation;
export type RequestKind = "http" | "transcription" | "web" | ContentRequestKind;

// Web and transcription are identified only by a client path or gateway label,
// never by a usage format or a case-insensitive match.
function contentKind(value: string | undefined) {
  const label = value?.toLowerCase();
  if (label === "web" || label === "transcription" || !isLlmEndpoint(label))
    return;
  return imageOperation(label) ?? "conversation";
}

// Mirror the monitor's trust boundary. A known label is enough, but an
// arbitrary proxy path also needs a model or provider before we inspect it.
export function requestKind(request: Record<string, unknown>): RequestKind {
  const endpoint = stringField(request, "endpoint");
  const inbound = stringField(request, "inbound_req_url");
  const model = stringField(request, "model");
  // The inbound path identifies voice and Web even when the model is missing.
  if (isTranscription(endpoint) || isTranscription(inbound))
    return "transcription";
  if (isWebRequest(endpoint) || isWebRequest(inbound)) return "web";
  if (isApprovalRequest(endpoint || inbound, model)) return "approval";
  const content = contentKind(endpoint);
  if (content) return content;

  const has_route_identity =
    model?.trim() || stringField(request, "provider_id")?.trim();
  if (has_route_identity) {
    for (const value of [
      request.endpoint,
      request.inbound_req_url,
      request.outbound_req_url,
    ]) {
      const path = endpointPath(value);
      if (!path) continue;
      const operation = imageOperation(path);
      if (operation) return operation;
      if (LLM_PATH_SUFFIXES.some((suffix) => path.endsWith(suffix)))
        return "conversation";
    }
  }
  // Image endpoints share the Responses token format. Use the recorded
  // operation before falling back to that generic format.
  const usage_kind = stringField(jsonRecord(request.usage_json) ?? {}, "kind");
  return contentKind(usage_kind) ?? "http";
}

export function isLlmRequest(request: Record<string, unknown>): boolean {
  return requestKind(request) !== "http";
}

export function readUsage(request: Record<string, unknown>): LlmUsage {
  const usage = jsonRecord(request.usage_json);
  return {
    kind: stringField(usage ?? {}, "kind"),
    input_tokens: nonNegativeNumber(usage, "input"),
    output_tokens: nonNegativeNumber(usage, "output"),
    total_tokens: nonNegativeNumber(usage, "total"),
    input_image_tokens: nonNegativeNumber(usage, "input_image_tokens"),
    input_text_tokens: nonNegativeNumber(usage, "input_text_tokens"),
    output_image_tokens: nonNegativeNumber(usage, "output_image_tokens"),
    output_text_tokens: nonNegativeNumber(usage, "output_text_tokens"),
    cache_read_tokens: nonNegativeNumber(usage, "cache_read"),
    cache_write_tokens: nonNegativeNumber(usage, "cache_write"),
    reasoning_tokens: nonNegativeNumber(usage, "reasoning"),
  };
}

export function hasGenerationOutput(messages: LlmMessageSummary[]) {
  return messages.some(
    (message) =>
      message.phase === "output" && message.kind === "image_generation_call",
  );
}

export function detailImageLabels(
  request: Record<string, unknown>,
  kind: RequestKind,
  generated = false,
) {
  const params = jsonRecord(request.params_json);
  const counts = jsonRecord(params?.image_input);
  const user = nonNegativeNumber(counts, "user");
  const tool = nonNegativeNumber(counts, "tool");
  return imageLabels(
    {
      active_image_input: params?.active_image_input === true,
      image_input:
        user !== undefined &&
        tool !== undefined &&
        Number.isInteger(user) &&
        Number.isInteger(tool)
          ? { user, tool }
          : undefined,
      output_image_tokens: readUsage(request).output_image_tokens,
    },
    {
      operation: imageOperation(kind),
      compaction:
        request.endpoint === "responses_compact" ||
        readRequestClassification(request)?.purpose === "compaction",
      generated,
    },
  );
}

export function tokenSummary(
  request: Record<string, unknown>,
): [string, number | undefined][] {
  if (!isLlmRequest(request)) return [];
  const { input_tokens, output_tokens, total_tokens } = readUsage(request);
  if (input_tokens !== undefined || output_tokens !== undefined) {
    return [
      ["Input tokens", input_tokens],
      ["Output tokens", output_tokens],
    ];
  }
  return total_tokens === undefined ? [] : [["Total tokens", total_tokens]];
}

export function buildLlmRequestOverview(
  request: Record<string, unknown>,
): LlmRequestOverviewModel | undefined {
  if (!isLlmRequest(request)) {
    return undefined;
  }

  const context = jsonRecord(request.ctx_json);
  const parameters = jsonRecord(request.params_json);
  const latency_ms = nonNegativeNumber(context, "latency_ms");
  const first_response_ms = nonNegativeNumber(context, "latency_header_ms");

  return {
    client_method: stringField(request, "inbound_req_method"),
    client_url:
      stringField(request, "inbound_req_url") ??
      stringField(request, "endpoint"),
    provider_method: stringField(request, "outbound_req_method"),
    provider_url: stringField(request, "outbound_req_url"),
    endpoint: stringField(request, "endpoint"),
    provider_id: stringField(request, "provider_id"),
    model: stringField(request, "model"),
    account_id: stringField(request, "account_id"),
    pipeline: stringField(context ?? {}, "pipeline_id"),
    mode: stringField(context ?? {}, "mode"),
    request_classification: readRequestClassification(request),
    stream:
      typeof parameters?.stream === "boolean" ? parameters.stream : undefined,
    client_status:
      numberField(request, "inbound_resp_status") ??
      numberField(request, "status"),
    provider_status: numberField(request, "outbound_resp_status"),
    latency_ms,
    first_response_ms,
    streamed_ms:
      latency_ms !== undefined && first_response_ms !== undefined
        ? Math.max(0, latency_ms - first_response_ms)
        : undefined,
    usage: readUsage(request),
  };
}

export function cacheReadPercent(usage: LlmUsage): number | undefined {
  if (
    usage.input_tokens === undefined ||
    usage.input_tokens === 0 ||
    usage.cache_read_tokens === undefined
  ) {
    return undefined;
  }
  return Math.min(100, (usage.cache_read_tokens / usage.input_tokens) * 100);
}
