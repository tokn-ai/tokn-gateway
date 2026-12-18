import type { LlmMessageSummary } from "./types";

const INPUT_WINDOW = 12;

export function splitExchange(messages: readonly LlmMessageSummary[]) {
  // Previous assistant turns are inputs too. Only the recorded phase marks
  // this request's output, and every item from that point stays together.
  const first_output = messages.findIndex((item) => item.phase === "output");
  const input_end = first_output < 0 ? messages.length : first_output;
  let start = Math.max(0, input_end - INPUT_WINDOW);
  for (let i = input_end - 1; i >= start; i--) {
    const item = messages[i];
    if (
      item.phase === "input" &&
      item.role === "user" &&
      item.kind === "message"
    ) {
      start = i;
      break;
    }
  }
  return { earlier: messages.slice(0, start), current: messages.slice(start) };
}
