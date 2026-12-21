import {
  buildLlmRequestOverview,
  cacheReadPercent,
  detailImageLabels,
  hasGenerationOutput,
  readUsage,
  isLlmRequest,
  messageHeading,
  messageRole,
  requestKind,
  tokenSummary,
} from "./llm-request.js";
import {
  classificationSourceLabel,
  readRequestClassification,
} from "./request-classification.js";

import { routingSummary } from "./routing-summary.js";
import { approvalDecision } from "./approval-review.js";

const approval = { endpoint: "responses", model: "codex-auto-review" };
for (const endpoint of [
  "responses",
  "/backend-api/codex/responses",
  "https://example.test/v1/responses?stream=true",
]) {
  assertEqual(
    requestKind({ ...approval, endpoint }),
    "approval",
    "the review model on Responses identifies an approval",
  );
}
assertEqual(
  requestKind({ model: approval.model, inbound_req_url: "/v1/responses" }),
  "approval",
  "the inbound URL identifies a review when its endpoint is missing",
);
for (const ordinary of [
  { ...approval, model: "codex-auto-review-preview" },
  { ...approval, endpoint: "responses_compact" },
  { ...approval, endpoint: "messages" },
  { ...approval, endpoint: "messages", inbound_req_url: "/v1/responses" },
  { model: approval.model, usage_json: { kind: "responses" } },
]) {
  assertEqual(
    requestKind(ordinary),
    "conversation",
    "other models, other endpoints and usage alone stay conversations",
  );
}
assertEqual(
  approvalDecision("allow"),
  { label: "Allowed", tone: "success" },
  "recorded allow decision",
);
assertEqual(
  approvalDecision("deny"),
  { label: "Denied", tone: "error" },
  "recorded deny decision",
);
assertEqual(
  approvalDecision(undefined),
  { label: "Decision unknown", tone: "neutral" },
  "an absent decision has no implied outcome",
);

assertEqual(
  routingSummary(
    JSON.stringify({
      mode: "route",
      profile_id: "default",
      route_id: "managed",
      attempt: 1,
      routing: {
        outcome: "cooling_down",
        retry_after_ms: 59880,
        cause: { provider_id: "primary", source: "upstream", status: 502 },
      },
    }),
  ),
  {
    policy: "Mode route · Profile default · Route managed · Attempt 2",
    decision:
      "Cooldown · primary upstream HTTP 502 · 59.9 s remaining at resolution",
  },
  "cooldown is a snapshot for the specific attempt",
);
assertEqual(
  routingSummary({
    mode: "exact",
    routing: { outcome: "selected", provider_id: "mine" },
  })?.decision,
  "Selected mine",
  "configured identity",
);
assertEqual(
  routingSummary({
    mode: "switch",
    routing: { outcome: "no_eligible_account" },
  })?.decision,
  "No eligible account",
  "eligibility is distinct from health",
);
assertEqual(
  routingSummary({
    routing: { outcome: "access_denied", provider_id: "private" },
  })?.decision,
  "Provider access denied",
  "redacted access failures",
);
assertEqual(
  routingSummary({ mode: "fuzzy", routing: { outcome: "unknown" } }),
  { policy: "Mode fuzzy", decision: undefined },
  "unknown future decision",
);
assertEqual(
  routingSummary({ mode: "route" }),
  { policy: "Mode route", decision: undefined },
  "historical mode",
);
assertEqual(
  routingSummary({ route_mode_hint: "exact" }),
  undefined,
  "ignore client hints",
);
assertEqual(routingSummary("bogus"), undefined, "unreadable context");

function assertEqual(actual: unknown, expected: unknown, message: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(
      `${message}\nexpected ${JSON.stringify(expected)}\nreceived ${JSON.stringify(actual)}`,
    );
  }
}

function assertDefined<T>(
  value: T | undefined,
  message: string,
): asserts value is T {
  if (value === undefined) {
    throw new Error(message);
  }
}

const request = {
  endpoint: "responses",
  inbound_req_method: "POST",
  inbound_req_url: "https://client.example/backend-api/codex/responses",
  inbound_resp_status: 200,
  outbound_req_method: "POST",
  outbound_req_url: "https://provider.example/v1/responses",
  outbound_resp_status: 200,
  provider_id: "codex",
  model: "gpt-5.6-sol",
  account_id: "account-1",
  params_json: { stream: true },
  ctx_json: {
    latency_ms: 5_036,
    latency_header_ms: 1_707,
    pipeline_id: "proxy",
    mode: "passthrough",
  },
  usage_json: {
    kind: "responses",
    input: 97_678,
    output: 166,
    total: 97_844,
    cache_read: 91_904,
    reasoning: 7,
  },
};

const vision = {
  ...request,
  params_json: {
    request_classification: {
      purpose: "image_understanding",
      source: "request_field",
    },
  },
};
assertEqual(
  readRequestClassification(vision),
  undefined,
  "legacy image purposes can refer to historical images",
);
assertEqual(
  detailImageLabels(vision, "conversation"),
  {},
  "a legacy purpose alone cannot identify current input",
);
assertEqual(
  detailImageLabels(request, "conversation"),
  {},
  "ordinary conversation",
);
assertEqual(
  requestKind({ ...request, endpoint: "/backend-api/codex/images/edits" }),
  "images_edits",
  "direct image route takes precedence over generic usage format",
);
assertEqual(
  readUsage({ usage_json: { output_text_tokens: 0 } }).output_text_tokens,
  0,
  "explicit zero preserved",
);
assertEqual(
  detailImageLabels({ usage_json: { input_image_tokens: 3 } }, "conversation"),
  {},
  "input tokens can include prior turns",
);
const prior_image = {
  index: 0,
  role: "user",
  phase: "input",
  kind: "message",
  name: null,
  call_id: null,
  preview: null,
  truncated: false,
  content_bytes: 12,
  image_count: 1,
};
const follow_up = {
  params_json: JSON.stringify({ active_image_input: false }),
  usage_json: { input_image_tokens: 3 },
};
assertEqual(
  hasGenerationOutput([
    prior_image,
    { ...prior_image, kind: "image_generation_call" },
  ]),
  false,
  "previous images and hosted calls cannot trigger generation",
);
assertEqual(
  hasGenerationOutput([
    { ...prior_image, kind: "image_generation_call", phase: "output" },
  ]),
  true,
  "a hosted call in this response indicates image generation",
);
assertEqual(
  detailImageLabels(follow_up, "conversation"),
  {},
  "replayed usage cannot relabel a new text request",
);
assertEqual(
  detailImageLabels(
    { params_json: { active_image_input: true } },
    "conversation",
  ),
  { input: "Image input" },
  "an active image is visible even when the body is unavailable",
);
assertEqual(
  detailImageLabels(
    {
      params_json: JSON.stringify({
        active_image_input: true,
        image_input: { user: 0, tool: 2 },
      }),
      usage_json: { output_image_tokens: 5 },
    },
    "conversation",
  ),
  { input: "2 images from tool results", generation: "Image generation" },
  "input and generation can coexist on a conversation",
);
assertEqual(
  detailImageLabels(
    {
      params_json: {
        active_image_input: true,
        image_input: { user: 1, tool: 0 },
      },
    },
    "approval",
  ),
  { input: "1 image from user" },
  "approval reviews preserve input counts",
);
assertEqual(
  detailImageLabels({}, "images_edits"),
  { input: "Image input", generation: "Image generation" },
  "edits use both indicators even without usage",
);
assertEqual(
  detailImageLabels(request, "conversation", true),
  { generation: "Image generation" },
  "a recorded call supplies the indicator without output token usage",
);
for (const image_input of [
  null,
  {},
  { user: 1, tool: -1 },
  { user: 0, tool: 0 },
  { user: "2", tool: 0 },
]) {
  assertEqual(
    detailImageLabels(
      { params_json: { active_image_input: true, image_input } },
      "conversation",
    ),
    { input: "Image input" },
    "missing or invalid counts retain the generic input icon",
  );
}

assertEqual(
  isLlmRequest(request),
  true,
  "known endpoint is classified as LLM traffic",
);
assertEqual(
  isLlmRequest({
    outbound_req_url: "https://example.test/v1/chat/completions",
    model: "gpt-test",
  }),
  true,
  "known model route is classified without usage",
);
assertEqual(
  isLlmRequest({ outbound_req_url: "https://example.test/messages" }),
  false,
  "an HTTP path alone does not turn arbitrary traffic into an LLM request",
);
assertEqual(
  isLlmRequest({ endpoint: "search", usage_json: null }),
  false,
  "ordinary HTTP traffic keeps the generic overview",
);
assertEqual(
  isLlmRequest({
    endpoint: "/backend-api/codex/responses/compact",
    inbound_req_url:
      "https://example.test/backend-api/codex/responses/compact?source=test",
    model: "gpt-test",
  }),
  true,
  "a routed compaction endpoint uses the LLM overview",
);
assertEqual(
  isLlmRequest({ inbound_req_url: "/v1/responses/compact" }),
  false,
  "a compaction path alone does not classify arbitrary HTTP traffic",
);
assertEqual(
  isLlmRequest({ endpoint: "/v1/responses/compact/", provider_id: "provider" }),
  true,
  "a saved routed operation is enough when URLs were omitted",
);
assertEqual(
  isLlmRequest({ endpoint: "/v1/messages", model: " " }),
  false,
  "blank model labels do not identify an LLM route",
);
assertEqual(
  isLlmRequest({ endpoint: "/v1/messages/count_tokens", model: "test" }),
  false,
  "token counting stays outside the model request view",
);

for (const source of [
  "endpoint",
  "request_field",
  "codex_prompt",
  "claude_code_prompt",
  "opencode_prompt",
] as const) {
  const classification = { purpose: "compaction", source };
  assertEqual(
    readRequestClassification({
      params_json: { request_classification: classification },
    }),
    classification,
    `${source} classification is read from decoded metadata`,
  );
  assertEqual(
    readRequestClassification({
      params_json: JSON.stringify({ request_classification: classification }),
    }),
    classification,
    `${source} classification is read from serialized metadata`,
  );
  assertEqual(
    readRequestClassification({ request_classification: classification }),
    classification,
    `${source} classification is read from a summary`,
  );
}
for (const params_json of [
  undefined,
  null,
  "invalid json",
  { stream: false },
  { request_classification: null },
  { request_classification: { purpose: "unknown", source: "endpoint" } },
  { request_classification: { purpose: "compaction", source: "unknown" } },
  { request_classification: { purpose: "compaction", source: "toString" } },
]) {
  assertEqual(
    readRequestClassification({ params_json }),
    undefined,
    "absent, malformed, or future classification remains unclassified",
  );
}
assertEqual(
  classificationSourceLabel("claude_code_prompt"),
  "Claude Code prompt",
  "the detection source label identifies the client",
);

assertEqual(
  tokenSummary(request),
  [
    ["Input tokens", 97678],
    ["Output tokens", 166],
  ],
  "show the recorded input and output separately",
);
assertEqual(
  tokenSummary({ ...request, usage_json: '{"total":18}' }),
  [["Total tokens", 18]],
  "an older recording can supply only a total",
);
assertEqual(
  tokenSummary({ ...request, usage_json: { input: -1, output: 0 } }),
  [
    ["Input tokens", undefined],
    ["Output tokens", 0],
  ],
  "missing input is distinct from zero output",
);
assertEqual(
  tokenSummary({ endpoint: "responses", usage_json: null }),
  [],
  "no token row for missing usage",
);
assertEqual(
  tokenSummary({ endpoint: "health", usage_json: { total: 10 } }),
  [],
  "generic HTTP counts are not token counts",
);

const call = {
  role: "assistant",
  kind: "function_call",
  phase: "input",
  name: "read_file",
  call_id: "call_0123456789",
};
assertEqual(
  messageHeading(call),
  { title: "Tool call · read_file", meta: "Input · …23456789" },
  "a prior tool call can appear in input",
);
assertEqual(
  messageHeading({ ...call, role: "tool", kind: "function_call_output" }),
  { title: "Tool result · read_file", meta: "Input · …23456789" },
  "the result shares the call identifier",
);
assertEqual(
  messageHeading({
    ...call,
    role: "tool",
    kind: "computer_call_output",
    image_count: 1,
  }),
  { title: "Tool result · read_file", meta: "Input · 1 image · …23456789" },
  "tool screenshots keep their count and result label",
);
assertEqual(
  messageRole({ role: "assistant", kind: "image_generation_call" }),
  "imagePlus",
  "generated images have a distinct icon",
);
assertEqual(
  messageHeading({
    role: "assistant",
    kind: "message",
    phase: "output",
    name: null,
    call_id: null,
  }),
  { title: "assistant", meta: "Output" },
  "a message needs only its role and phase",
);

const overview = buildLlmRequestOverview(request);
assertEqual(
  requestKind({ model: "gpt-image-2", endpoint: "/proxy/images/edits" }),
  "images_edits",
  "recognize a routed image edit without token metadata",
);
assertEqual(
  requestKind({
    provider_id: "test",
    inbound_req_url: "https://example.test/V1/images/GENERATIONS/?key=private",
  }),
  "images_generations",
  "recognize paths without query parameters",
);
assertEqual(
  requestKind({ endpoint: "images_variations" }),
  "images_variations",
  "typed image labels do not need a route",
);
assertEqual(
  requestKind({ model: "gpt-image-2", endpoint: "responses" }),
  "conversation",
  "an image model alone does not identify an Images endpoint",
);
assertEqual(
  requestKind({ endpoint: "/v1/images/edits" }),
  "http",
  "an unmatched path alone does not trigger image inspection",
);
assertEqual(
  requestKind({ provider_id: "test", endpoint: "/other?next=/images/edits" }),
  "http",
  "queries cannot select a detail type",
);
assertEqual(
  messageHeading({ ...call, kind: "image_generation_call", phase: "output" }),
  { title: "Image generation", meta: "Output" },
  "hosted image generation is named in the conversation",
);
assertEqual(
  messageHeading({
    ...call,
    role: "user",
    kind: "message",
    image_count: 2,
    call_id: null,
  }),
  { title: "user", meta: "Input · 2 images" },
  "show images even alongside a nonempty text preview",
);
assertDefined(overview, "LLM overview is built");
assertEqual(
  overview.usage,
  {
    kind: "responses",
    input_tokens: 97_678,
    output_tokens: 166,
    total_tokens: 97_844,
    cache_read_tokens: 91_904,
    cache_write_tokens: undefined,
    reasoning_tokens: 7,
  },
  "normalized usage fields are preserved",
);
assertEqual(
  overview.streamed_ms,
  3_329,
  "streaming duration excludes first-response latency",
);
assertEqual(
  cacheReadPercent(overview.usage)?.toFixed(1),
  "94.1",
  "cache reuse is relative to normalized input",
);

const stringOverview = buildLlmRequestOverview({
  endpoint: "custom",
  usage_json: JSON.stringify({
    kind: "messages",
    input: 12,
    output: 3,
    cache_write: 4,
  }),
  params_json: JSON.stringify({ stream: false }),
  ctx_json: JSON.stringify({ latency_ms: 250 }),
});
assertDefined(stringOverview, "serialized JSON columns are accepted");
assertEqual(stringOverview.stream, false, "serialized stream mode is parsed");
const compactionOverview = buildLlmRequestOverview({
  endpoint: "responses",
  params_json: {
    stream: false,
    request_classification: { purpose: "compaction", source: "endpoint" },
  },
});
assertDefined(compactionOverview, "compaction overview is built");
assertEqual(
  compactionOverview.request_classification,
  { purpose: "compaction", source: "endpoint" },
  "the overview preserves purpose and detection source",
);
assertEqual(
  stringOverview.usage.cache_write_tokens,
  4,
  "serialized cache writes are parsed",
);
assertEqual(
  stringOverview.first_response_ms,
  undefined,
  "missing first-response latency stays absent",
);

assertEqual(
  cacheReadPercent({
    kind: undefined,
    input_tokens: 0,
    output_tokens: undefined,
    total_tokens: undefined,
    cache_read_tokens: 0,
    cache_write_tokens: undefined,
    reasoning_tokens: undefined,
  }),
  undefined,
  "zero input does not produce an invalid percentage",
);

console.log("llm-request-overview tests passed");
