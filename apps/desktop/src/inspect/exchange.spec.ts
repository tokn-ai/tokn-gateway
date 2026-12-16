import { strict as assert } from "node:assert";
import { splitExchange } from "./exchange";
import type { LlmMessageSummary } from "./types";

function item(
  index: number,
  role: string,
  phase = "input",
  kind = "message",
): LlmMessageSummary {
  return {
    index,
    role,
    phase,
    kind,
    name: null,
    call_id: null,
    preview: null,
    truncated: false,
    content_bytes: 0,
  };
}

function check(messages: readonly LlmMessageSummary[], start: number) {
  const { earlier, current } = splitExchange(messages);
  assert.equal(earlier.length, start);
  assert.equal(current.length, messages.length - start);
  // Lazy detail queries use the original index, even after slicing.
  [...earlier, ...current].forEach((message, i) =>
    assert.equal(message, messages[i]),
  );
}

check([], 0);
check([item(0, "system"), item(1, "assistant")], 0);
const inputs = [
  item(3, "user"),
  item(7, "assistant"),
  item(9, "user"),
  item(11, "assistant", "input", "function_call"),
  item(12, "tool", "input", "function_call_output"),
  item(15, "user", "input", "tool_result"),
];
check(inputs, 2);
const outputs = Array.from({ length: 40 }, (_, i) =>
  item(i + 1000, "assistant", "output"),
);
check(outputs, 0);
check([...inputs, ...outputs], 2);
check([...inputs, ...outputs, item(1040, "user")], 2);

const tools = Array.from({ length: 600 }, (_, i) =>
  i % 2
    ? item(i + 1, "tool", "input", "tool_result")
    : item(i + 1, "assistant", "input", "tool_call"),
);
check(tools, tools.length - 12);
check([...tools, ...outputs], tools.length - 12);
check([item(0, "user"), ...tools, ...outputs], 1 + tools.length - 12);
check([...tools, item(601, "user"), ...outputs], tools.length);
