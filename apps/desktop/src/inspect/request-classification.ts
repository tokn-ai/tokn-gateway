import { jsonRecord } from "./format.js";
import type { RequestClassification } from "./types.js";

const SOURCE_LABELS: Record<RequestClassification["source"], string> = {
  endpoint: "Compaction endpoint",
  request_field: "Request field",
  codex_prompt: "Codex prompt",
  claude_code_prompt: "Claude Code prompt",
  opencode_prompt: "OpenCode prompt",
};

export function readRequestClassification(
  request: Record<string, unknown>,
): RequestClassification | undefined {
  const parameters = jsonRecord(request.params_json);
  const classification = jsonRecord(
    parameters?.request_classification ?? request.request_classification,
  );
  if (
    (classification?.purpose !== "compaction" &&
      classification?.purpose !== "image_understanding") ||
    typeof classification.source !== "string" ||
    !Object.hasOwn(SOURCE_LABELS, classification.source)
  ) {
    return undefined;
  }
  return {
    purpose: classification.purpose,
    source: classification.source as RequestClassification["source"],
  };
}

export function classificationLabel(classification: RequestClassification) {
  return classification.purpose === "image_understanding"
    ? "Image understanding"
    : "Compaction";
}

export function classificationSourceLabel(
  source: RequestClassification["source"],
): string {
  return SOURCE_LABELS[source];
}
