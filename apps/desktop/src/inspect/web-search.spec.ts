import { requestKind } from "./llm-request.js";
import {
  decodedBase64ByteLength,
  inspectWebSearch,
  safeHttpUrl,
  webActionSummary,
  webSearchOperationSummary,
} from "./web-search.js";

function assertEqual(actual: unknown, expected: unknown, message: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(
      `${message}\nexpected ${JSON.stringify(expected)}\nreceived ${JSON.stringify(actual)}`,
    );
  }
}

const inspection = inspectWebSearch(
  {
    input: [
      {
        role: "user",
        content: [{ type: "input_text", text: "Original prompt" }],
      },
    ],
    commands: {
      search_query: [
        { q: "rust sqlite viewer", domains: ["docs.rs"], recency: 30 },
      ],
      response_length: "short",
    },
    settings: { allowed_callers: ["direct"], external_web_access: false },
  },
  {
    output: "A compact synthesis",
    encrypted_output: "AQIDBA==",
    results: [
      {
        type: "text_result",
        domain: "docs.rs",
        ref_id: "turn1search0",
        title: "A result",
        url: "https://docs.rs/example",
        snippet: "Result snippet",
      },
    ],
  },
);

assertEqual(
  inspection,
  {
    operations: [
      {
        kind: "search_query",
        value: "rust sqlite viewer",
        domains: ["docs.rs"],
        recency_days: 30,
      },
    ],
    response_length: "short",
    allowed_callers: ["direct"],
    external_web_access: false,
    prompt: "Original prompt",
    output: "A compact synthesis",
    results: [
      {
        type: "text_result",
        domain: "docs.rs",
        ref_id: "turn1search0",
        snippet: "Result snippet",
        title: "A result",
        url: "https://docs.rs/example",
      },
    ],
    encrypted_output_bytes: 4,
  },
  "search payloads should become a compact inspection",
);

const open_inspection = inspectWebSearch(
  {
    commands: {
      open: [
        { ref_id: "https://example.com/one" },
        { ref_id: "turn1view0", lineno: 42 },
      ],
      response_length: "long",
    },
  },
  {},
);
assertEqual(
  open_inspection.operations,
  [
    { kind: "open", value: "https://example.com/one" },
    { kind: "open", value: "turn1view0", line_number: 42 },
  ],
  "open commands should be represented as web operations",
);
assertEqual(
  webSearchOperationSummary(open_inspection.operations),
  "0 queries · 2 fetches",
  "open requests need an accurate heading",
);
assertEqual(
  webSearchOperationSummary(inspection.operations),
  "1 query · 0 fetches",
  "one query has no fetches",
);
for (const request of [
  null,
  {},
  { commands: { unknown: [{}] } },
  { commands: { search_query: [{ q: "" }], click: [{ ref_id: "item" }] } },
  { input: [{ commands: { open: [{ ref_id: "item" }] } }] },
]) {
  assertEqual(
    webSearchOperationSummary(inspectWebSearch(request, {}).operations),
    "Actions unavailable",
    "missing or unrecognized commands have no known counts",
  );
}
assertEqual(webActionSummary(undefined), undefined, "pending web actions");
assertEqual(
  webSearchOperationSummary([], { queries: 1, fetches: 2 }),
  "1 query · 2 fetches",
  "keep counts recovered from the provider request when client actions are unavailable",
);
assertEqual(
  webSearchOperationSummary(inspection.operations, { queries: 1, fetches: 2 }),
  "1 query · 0 fetches",
  "the detail heading counts the client actions shown when present",
);
assertEqual(
  webActionSummary({ queries: 0, fetches: 0 }),
  undefined,
  "unavailable web actions",
);
assertEqual(
  webActionSummary({ queries: 2, fetches: 1 }),
  "2 queries · 1 fetch",
  "batched queries and one fetch",
);
const mixed = inspectWebSearch(
  {
    commands: {
      search_query: [{ q: "release notes" }],
      open: [{ ref_id: "turn1search0" }],
      click: [{ ref_id: "turn1view0", id: 0 }],
      find: [{ ref_id: "turn1view1", pattern: "Changes" }],
    },
  },
  null,
);
assertEqual(
  mixed.operations,
  [
    { kind: "search_query", value: "release notes", domains: [] },
    { kind: "open", value: "turn1search0" },
    { kind: "click", value: "turn1view0", link_id: 0 },
    { kind: "find", value: "turn1view1", pattern: "Changes" },
  ],
  "the Web tab preserves every recorded query and fetch operation",
);
assertEqual(
  webSearchOperationSummary(mixed.operations),
  "1 query · 3 fetches",
  "opens, clicks and finds count separately from searches",
);

assertEqual(
  decodedBase64ByteLength("AQID"),
  3,
  "unpadded base64 should have a decoded size",
);
assertEqual(
  decodedBase64ByteLength("gA-_"),
  3,
  "URL-safe base64 should have a decoded size",
);
assertEqual(
  decodedBase64ByteLength("not base64!"),
  undefined,
  "invalid base64 should not have a decoded size",
);
const web_path = "/backend-api/codex/alpha/search";
for (const web of [
  { endpoint: "web" },
  { endpoint: web_path },
  { inbound_req_url: `https://example.test${web_path}?feature=1` },
]) {
  assertEqual(requestKind(web), "web", "web traffic needs no model or usage");
}
for (const other of [
  { endpoint: "search" },
  { endpoint: "WEB" },
  { endpoint: "/backend-api/codex/responses" },
  { endpoint: web_path + "/" },
  { inbound_req_url: "/proxy" + web_path },
  { inbound_req_url: "/other?next=" + web_path },
  { outbound_req_url: web_path, provider_id: "test" },
  { usage_json: { kind: "web" } },
  { usage_json: { kind: "WEB" } },
]) {
  assertEqual(
    requestKind(other),
    "http",
    "only an exact inbound Web request qualifies",
  );
}
assertEqual(
  safeHttpUrl("https://example.com/result"),
  "https://example.com/result",
  "HTTPS result URLs should be links",
);
assertEqual(
  safeHttpUrl("javascript:alert(1)"),
  undefined,
  "unsafe result URLs should not be links",
);

console.log("web-search tests passed");
