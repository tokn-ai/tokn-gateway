import { strict as assert } from "node:assert";
import { imageMessageText, messageText } from "./message-text";

const picture = { type: "input_image", image_url: "private" };
assert.equal(
  imageMessageText({
    content: [
      picture,
      { type: "input_text", text: "Compare" },
      {
        type: "tool_result",
        content: [picture, { type: "text", text: "Second" }],
      },
    ],
  }),
  "Compare\nSecond",
);
assert.equal(imageMessageText({ output: [picture] }), undefined);
assert.equal(
  imageMessageText({
    type: "image_generation_call",
    result: "bytes",
    revised_prompt: "A still life",
  }),
  "A still life",
);

const source = '  const value = "hello";\n  return value;\n';
assert.equal(messageText(source), source);
assert.equal(messageText({ role: "user", content: source }), source);
assert.equal(messageText({ type: "message", input_text: source }), source);
assert.equal(messageText({ role: "assistant", output_text: source }), source);
assert.equal(
  messageText({
    type: "message",
    role: "assistant",
    content: [
      { type: "output_text", text: "first" },
      { type: "text", text: "second" },
      "third",
    ],
  }),
  "first\nsecond\nthird",
);
assert.equal(
  messageText({ content: [{ type: "input_text", text: source }] }),
  source,
);
assert.equal(
  messageText({
    type: "reasoning",
    summary: [{ type: "summary_text", text: "a" }],
  }),
  "a",
);
assert.equal(messageText({ type: "function_call", arguments: "{}" }), "{}");
assert.equal(
  messageText({ type: "function_call_output", output: source }),
  source,
);
assert.equal(messageText({ type: "custom_tool_call", input: source }), source);

for (const value of [
  undefined,
  null,
  "",
  { content: [] },
  { content: [" ", "\n"] },
  { content: ["hello", { type: "image", text: "alt" }] },
  { content: [{ type: "tool_result", content: "result" }, "hello"] },
  { content: ["hello", null] },
  { content: "hello", tool_calls: [{ name: "fetch" }] },
  { type: "compaction", encrypted_content: "opaque" },
  { arguments: { text: "value" } },
]) {
  assert.equal(messageText(value), undefined);
}
