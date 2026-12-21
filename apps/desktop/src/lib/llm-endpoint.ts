const imageOperations = {
  images_edits: { label: "Image edit", path: "/images/edits" },
  images_generations: {
    label: "Image generation",
    path: "/images/generations",
  },
  images_variations: { label: "Image variation", path: "/images/variations" },
} as const;
export type ImageOperation = keyof typeof imageOperations;
const imageKeys = Object.keys(imageOperations) as ImageOperation[];

export const TRANSCRIPTION_PATH = "/backend-api/transcribe";
export const WEB_PATH = "/backend-api/codex/alpha/search";
export const APPROVAL_MODEL = "codex-auto-review";

// Match the gateway's inbound path check without resolving or fetching URLs.
function inboundPath(value: string | null | undefined) {
  if (!value) return "";
  const target = value.split(/[?#]/, 1)[0];
  return target.replace(/^https?:\/\/[^/]+/i, "");
}

export function isTranscription(value: string | null | undefined): boolean {
  return value === "transcription" || inboundPath(value) === TRANSCRIPTION_PATH;
}

export function isWebRequest(value: string | null | undefined): boolean {
  return value === "web" || inboundPath(value) === WEB_PATH;
}

export function isApprovalRequest(
  endpoint: string | null | undefined,
  model: string | null | undefined,
): boolean {
  return (
    model === APPROVAL_MODEL &&
    /(?:^|\/)responses\/*$/i.test(inboundPath(endpoint))
  );
}

export function imageOperationLabel(operation: ImageOperation): string {
  return imageOperations[operation].label;
}

// As in the gateway's llm_path_hint, a path is only a hint. Callers must
// check for a model or provider before classifying a request from its URL.
export function imageOperation(
  value: string | null | undefined,
): ImageOperation | undefined {
  if (!value) return;
  const label = value.toLowerCase();
  if (!label.includes("/")) return imageKeys.find((key) => key === label);
  try {
    const path = new URL(label, "https://inspector.invalid").pathname.replace(
      /\/+$/,
      "",
    );
    return imageKeys.find((key) => path.endsWith(imageOperations[key].path));
  } catch {
    return undefined;
  }
}

// Live supplies safe operation labels. Investigate also reads older usage
// records, which call the chat completions operation "chat".
const operations = new Set([
  "chat",
  "chat_completions",
  "messages",
  "responses",
  "responses_compact",
  "transcription",
  "web",
  ...imageKeys,
]);

export function isLlmEndpoint(value: string | null | undefined): boolean {
  return Boolean(value && operations.has(value.toLowerCase()));
}
