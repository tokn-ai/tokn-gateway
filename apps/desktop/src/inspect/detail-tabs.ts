import type { DetailTab } from "./types";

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

export function detailTabs(llm: boolean) {
  return llm ? llmTabs : httpTabs;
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
