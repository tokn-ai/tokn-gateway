import type { DetailTab } from "./types";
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

export function detailTabs(kind: RequestKind) {
  if (kind === "conversation" || kind === "approval") return llmTabs;
  if (kind === "http") return httpTabs;
  if (kind === "transcription" || kind === "web")
    return [{ id: "overview", ...operations[kind] }, ...sharedTabs] as const;
  return [
    { id: "overview", label: imageOperationLabel(kind), icon: "image" },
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
