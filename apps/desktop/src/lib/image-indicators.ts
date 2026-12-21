import type { ImageOperation } from "./llm-endpoint";
import type { ImageIndicators, ImageInputCounts } from "./types";

export interface ImageLabels {
  input?: string;
  generation?: string;
}

export function imageCountLabel(count: number) {
  return `${count.toLocaleString()} ${count === 1 ? "image" : "images"}`;
}

function inputLabel(counts?: ImageInputCounts | null) {
  if (!counts) return "Image input";
  const { user, tool } = counts;
  return (
    [
      user && `${imageCountLabel(user)} from user`,
      tool && `${imageCountLabel(tool)} from tool results`,
    ]
      .filter(Boolean)
      .join(" · ") || "Image input"
  );
}

// An edit can have both indicators. Input token totals and earlier messages
// describe the entire context, so neither establishes a current image.
export function imageLabels(
  row: ImageIndicators,
  {
    operation,
    compaction,
    generated,
  }: {
    operation?: ImageOperation;
    compaction?: boolean;
    generated?: boolean;
  },
): ImageLabels {
  if (compaction) return {};
  const labels: ImageLabels = {};
  if (
    row.active_image_input ||
    operation === "images_edits" ||
    operation === "images_variations"
  ) {
    labels.input = inputLabel(
      row.active_image_input ? row.image_input : undefined,
    );
  }
  if (operation || generated || (row.output_image_tokens ?? 0) > 0) {
    labels.generation = "Image generation";
  }
  return labels;
}
