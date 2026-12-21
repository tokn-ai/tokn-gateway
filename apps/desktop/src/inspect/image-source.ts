// Multipart uploads are stored as bytes, then encoded for the desktop bridge.
const MAX_ENCODED_LENGTH = Math.ceil((10 * 1024 * 1024) / 3) * 4;
const imageTypes = new Set<unknown>([
  "image",
  "image_url",
  "input_image",
  "output_image",
  "image_generation_call",
  "computer_screenshot",
]);

// Captures can include large strings. Never parse message text as nested JSON.
function record(value: unknown): Record<string, unknown> | undefined {
  if (value && typeof value === "object" && !Array.isArray(value)) {
    return value as Record<string, unknown>;
  }
}

export function messageImages(value: unknown): unknown[] {
  const message = record(value);
  if (imageTypes.has(message?.type)) return [value];
  if (
    message?.type === "computer_call_output" &&
    record(message.output)?.type === "computer_screenshot"
  ) {
    return [message.output];
  }
  const parts = message?.content ?? message?.output ?? value;
  if (!Array.isArray(parts)) return [];
  // Messages can wrap image parts one level deeper in a tool result.
  return parts
    .flatMap((part) => {
      const block = record(part);
      return block?.type === "tool_result" && Array.isArray(block.content)
        ? block.content
        : [part];
    })
    .filter((part) => imageTypes.has(record(part)?.type));
}

function imageFormat(data: string) {
  // Sixteen base64 characters cover the longest signature (12 bytes for WebP).
  const header = atob(data.slice(0, 16));
  if (header.startsWith("\x89PNG\r\n\x1a\n")) return "png";
  if (header.startsWith("\xff\xd8\xff")) return "jpeg";
  if (header.startsWith("GIF87a") || header.startsWith("GIF89a")) return "gif";
  if (header.startsWith("RIFF") && header.slice(8) === "WEBP") return "webp";
}

export function imageSource(
  value: unknown,
): { src: string } | { reason: string } {
  const image = record(value);
  const source = record(image?.source);
  const encoded =
    image?.b64_json ??
    (image?.type === "image_generation_call" ? image.result : undefined) ??
    source?.data ??
    source?.url ??
    record(image?.image_url)?.url ??
    image?.image_url ??
    image?.url ??
    image?.image_base64 ??
    image?.base64 ??
    image?.data ??
    image?.image ??
    value;
  if (image?.file_id || source?.file_id) {
    return { reason: "Only a file reference was recorded." };
  }
  if (typeof encoded !== "string" || !encoded) {
    return { reason: "No image data was recorded." };
  }
  if (/^(?:https?:)?\/\//i.test(encoded)) {
    return { reason: "Remote images are not loaded." };
  }

  // Only build a local raster URL from verified bytes. Never forward a
  // captured URL, media type or other attributes to the browser.
  const prefix = /^data:image\/(png|jpe?g|webp|gif);base64,/i.exec(encoded);
  const data = prefix ? encoded.slice(prefix[0].length) : encoded;
  if (data.length > MAX_ENCODED_LENGTH) {
    return { reason: "Image exceeds the 10 MiB preview limit." };
  }
  const remainder = data.length % 4;
  if (
    remainder === 1 ||
    (remainder !== 0 && data.endsWith("=")) ||
    !/^[A-Za-z0-9+/]+={0,2}$/.test(data)
  ) {
    return { reason: "Invalid or unsupported image data." };
  }
  const format = imageFormat(data);
  const declared = prefix?.[1].toLowerCase().replace("jpg", "jpeg");
  if (!format || (declared && declared !== format)) {
    return { reason: "Invalid or unsupported image format." };
  }
  return { src: `data:image/${format};base64,${data}` };
}
