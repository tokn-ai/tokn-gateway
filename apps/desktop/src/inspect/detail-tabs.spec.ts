import { strict as assert } from "node:assert";
import {
  detailTabs,
  parseDetailTab,
  requestIdentity,
  requestProtocol,
} from "./detail-tabs";

const llm = detailTabs("conversation").map((item) => item.id);
assert.deepEqual(llm, ["overview", "tools", "payloads", "metadata"]);
assert.deepEqual(detailTabs("approval"), detailTabs("conversation"));
assert.deepEqual(requestIdentity("approval"), {
  label: "Approval",
  icon: "shield",
});
assert.deepEqual(requestIdentity("web"), { label: "Web", icon: "globe" });
for (const [endpoint, label] of [
  ["chat", "Chat Completions"],
  ["chat_completions", "Chat Completions"],
  ["/v1/chat/completions", "Chat Completions"],
  ["messages", "Messages"],
  ["responses", "Responses"],
  ["responses_compact", "Compact"],
  ["https://example.test/v1/responses/compact/?stream=true", "Compact"],
]) {
  assert.equal(requestProtocol("conversation", { endpoint }), label);
}
assert.equal(
  requestProtocol("conversation", {
    endpoint: "messages",
    inbound_req_url: "/v1/chat/completions",
    protocol: "responses",
  }),
  "Messages",
);
assert.equal(
  requestProtocol("conversation", {
    endpoint: "route",
    inbound_req_url: "/v1/messages?model=test",
    outbound_req_url: "/v1/responses",
  }),
  "Messages",
);
assert.equal(
  requestProtocol("conversation", { protocol: "responses_compact" }),
  "Compact",
);
assert.equal(
  requestProtocol("conversation", { outbound_req_url: "/v1/responses" }),
  "Responses",
);
assert.equal(
  requestProtocol("conversation", {
    inbound_req_url: "/v1/messages/count_tokens",
  }),
  undefined,
);
assert.equal(
  requestProtocol("http", { inbound_req_url: "/v1/messages" }),
  undefined,
);
assert.equal(requestProtocol("approval", {}), "Approval · Responses");
assert.equal(requestProtocol("transcription", {}), "Transcription");
assert.equal(
  requestProtocol("images_edits", { protocol: "responses" }),
  "Image edit",
);
assert.equal(requestProtocol("web", {}), "Web");
for (const [queries, fetches, label] of [
  [0, 0, "Web"],
  [2, 0, "Web query"],
  [0, 3, "Web fetch"],
  [1, 1, "Web query + fetch"],
] as const)
  assert.equal(
    requestProtocol("web", { web_actions: { queries, fetches } }),
    label,
  );
assert.deepEqual(
  detailTabs("web").map(({ id, label }) => [id, label]),
  [
    ["overview", "Web"],
    ["payloads", "Payloads"],
    ["metadata", "Metadata"],
  ],
);
assert.deepEqual(
  detailTabs("http").map((item) => item.id),
  ["overview", "payloads", "metadata"],
);
assert.deepEqual(
  detailTabs("images_edits").map((item) => item.label),
  ["Image edit", "Payloads", "Metadata"],
);
assert.equal(detailTabs("images_generations")[0].label, "Image generation");
assert.deepEqual(
  detailTabs("transcription").map(({ id, label }) => [id, label]),
  [
    ["overview", "Transcription"],
    ["payloads", "Payloads"],
    ["metadata", "Metadata"],
  ],
);
for (const tab of llm) assert.equal(parseDetailTab(tab), tab);
assert.equal(parseDetailTab("client"), "payloads");
assert.equal(parseDetailTab("provider"), "payloads");
assert.equal(parseDetailTab("raw"), "metadata");
assert.equal(parseDetailTab(null), "overview");
assert.equal(parseDetailTab("unknown"), "overview");
