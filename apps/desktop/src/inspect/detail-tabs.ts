import type { DetailTab, RequestSummary } from "./types";
import type { RequestKind } from "./llm-request";
import { imageOperationLabel } from "../lib/llm-endpoint";

const sharedTabs = [
  { id: "payloads", label: "Payloads", icon: "payloads" },
  { id: "metadata", label: "Metadata", icon: "metadata" },
] as const;
const llmTabs = [
  { id: "overview", label: "Conversation", icon: "conversation" },
  { id: "tools", label: "Tools", icon: "tools" },
  ...sharedTabs,
] as const;
const httpTabs = [
  { id: "overview", label: "Overview", icon: "overview" },
  ...sharedTabs,
] as const;

const operations = {
  approval: { label: "Approval", icon: "shield" },
  web: { label: "Web", icon: "globe" },
  transcription: { label: "Transcription", icon: "microphone" },
} as const;

export function requestIdentity(kind: RequestKind) {
  if (kind === "approval" || kind === "web" || kind === "transcription")
    return operations[kind];
}

function conversationProtocol(value: string | null | undefined) {
  if (!value) return;
  const path = value
    .split(/[?#]/, 1)[0]
    .replace(/^https?:\/\/[^/]*/i, "")
    .replace(/\/+$/, "")
    .toLowerCase();
  if (path === "responses_compact" || path.endsWith("/responses/compact"))
    return "Compact";
  if (path === "responses" || path.endsWith("/responses")) return "Responses";
  if (path === "messages" || path.endsWith("/messages")) return "Messages";
  if (
    path === "chat" ||
    path === "chat_completions" ||
    path.endsWith("/chat/completions")
  )
    return "Chat Completions";
}

// Only use path hints after requestKind has identified a routed conversation.
// An arbitrary HTTP URL ending in /messages is still an HTTP request.
export function requestProtocol(
  kind: RequestKind,
  request: Partial<
    Pick<
      RequestSummary,
      "endpoint" | "inbound_req_url" | "protocol" | "web_actions"
    >
  > & {
    outbound_req_url?: string;
  },
) {
  switch (kind) {
    case "http":
      return;
    case "conversation":
      return (
        conversationProtocol(request.endpoint) ??
        conversationProtocol(request.inbound_req_url) ??
        conversationProtocol(request.outbound_req_url) ??
        conversationProtocol(request.protocol)
      );
    case "approval":
      return "Approval · Responses";
    case "web":
      if (request.web_actions?.queries)
        return request.web_actions.fetches ? "Web query + fetch" : "Web query";
      return request.web_actions?.fetches ? "Web fetch" : "Web";
    case "transcription":
      return operations.transcription.label;
    default:
      return imageOperationLabel(kind);
  }
}

export function detailTabs(kind: RequestKind) {
  if (kind === "conversation" || kind === "approval") return llmTabs;
  if (kind === "http") return httpTabs;
  if (kind === "transcription" || kind === "web")
    return [{ id: "overview", ...operations[kind] }, ...sharedTabs] as const;
  return [
    { id: "overview", label: imageOperationLabel(kind), icon: "imagePlus" },
    ...sharedTabs,
  ] as const;
}

export function parseDetailTab(tab: string | null): DetailTab {
  // Old history entries and shared links can still name the former sections.
  switch (tab) {
    case "tools":
      return "tools";
    case "client":
    case "provider":
    case "payloads":
      return "payloads";
    case "raw":
    case "metadata":
      return "metadata";
    default:
      return "overview";
  }
}
