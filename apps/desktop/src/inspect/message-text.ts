import { jsonRecord } from "./format.js";

const textTypes = new Set<unknown>([
  "text",
  "input_text",
  "output_text",
  "summary_text",
]);

function textPart(value: unknown): string | undefined {
  if (typeof value === "string") return value;
  const part = jsonRecord(value);
  if (!part || (part.type !== undefined && !textTypes.has(part.type))) {
    return undefined;
  }
  const text = part.text ?? part.input_text ?? part.output_text;
  return typeof text === "string" ? text : undefined;
}

// Used only when the image parts and the original message are also visible.
export function imageMessageText(value: unknown): string | undefined {
  const message = jsonRecord(value);
  if (message?.type === "image_generation_call") {
    return typeof message.revised_prompt === "string"
      ? message.revised_prompt
      : undefined;
  }
  const parts = message?.content ?? message?.output ?? value;
  if (!Array.isArray(parts)) return undefined;
  const lines = parts.flatMap((part) => {
    const block = jsonRecord(part);
    if (block?.type !== "tool_result") return textPart(part) ?? [];
    return Array.isArray(block.content)
      ? block.content.map(textPart)
      : (textPart(block.content) ?? []);
  });
  return lines.filter(Boolean).join("\n") || undefined;
}

export function messageText(value: unknown): string | undefined {
  if (typeof value === "string") return value.trim() ? value : undefined;
  const message = jsonRecord(value);
  if (message?.tool_calls || message?.function_call) return undefined;

  // Follow the viewer's text fields, but keep mixed messages in the raw view
  // so an image, tool call or other non-text part cannot silently disappear.
  const content =
    message?.content ??
    message?.text ??
    message?.input_text ??
    message?.output_text ??
    message?.output ??
    message?.arguments ??
    message?.input ??
    message?.summary ??
    value;
  if (typeof content === "string") return content.trim() ? content : undefined;
  if (!Array.isArray(content)) return undefined;
  const lines: string[] = [];
  for (const part of content) {
    const text = textPart(part);
    if (text === undefined) return undefined;
    lines.push(text);
  }
  const result = lines.join("\n");
  return result.trim() ? result : undefined;
}
