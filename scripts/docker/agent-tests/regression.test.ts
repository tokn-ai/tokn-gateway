import { describe, expect, test } from "bun:test";

import { zcodeCompaction } from "./regression-cases";
import { compareCapture } from "./regression";

const chat = { provider: "openai", upstream_endpoint: "chat_completions", body: zcodeCompaction.body };
const responses = {
  provider: "openai",
  upstream_endpoint: "responses",
  body: {
    model: "gpt-6.2-sol",
    reasoning: { effort: "high" },
    tools: [{ type: "function", name: "Read", strict: false }],
    stream: true,
  },
};

describe("offline OpenAI regression comparison", () => {
  test("detects the old Chat Completions selection and accepts the converted request", () => {
    expect(compareCapture(zcodeCompaction, chat, responses)).toMatchObject({
      reproduced: true,
      error: undefined,
      before: { endpoint: "chat_completions" },
      after: { endpoint: "responses", function_tools: 1, reasoning_effort: "high", streaming: true },
    });
    expect(compareCapture(zcodeCompaction, chat, chat).error).toContain("incompatible OpenAI endpoint");
  });

  test("requires the converted request to preserve tools, reasoning, and streaming", () => {
    for (const [patch, error] of [
      [{ tools: [] }, "function tools changed"],
      [{ reasoning: { effort: "low" } }, "reasoning effort changed"],
      [{ enable_thinking: true }, "reasoning fields leaked"],
      [{ stream: false }, "streaming changed"],
      [{ stream_options: { include_usage: true } }, "stream options leaked"],
    ] as const) {
      expect(compareCapture(zcodeCompaction, chat, { ...responses, body: { ...responses.body, ...patch } }).error).toContain(error);
    }
  });

  test("routes Luna with reasoning disabled to Responses and keeps the effort", () => {
    const body = { ...chat.body, model: "gpt-6-luna", reasoning_effort: "none", reasoning: { effort: "none" } };
    const request = { ...zcodeCompaction, body };
    const before = { ...chat, body };
    const after = { ...responses, body: { ...responses.body, model: body.model, reasoning: { effort: "none" } } };
    expect(compareCapture(request, before, after)).toMatchObject({ reproduced: true, error: undefined });
    expect(compareCapture(request, before, responses).error).toContain("reasoning effort changed");
  });

  test("detects a Messages tool request that still converts to incompatible Chat Completions", () => {
    const request = { endpoint: "messages", headers: [], body: {
      model: "gpt-6.2-sol", stream: true, thinking: { type: "adaptive" }, output_config: { effort: "high" },
      tools: [{ name: "Read", input_schema: { type: "object" } }],
    } };
    expect(compareCapture(request, chat, chat)).toMatchObject({
      inbound: { reasoning_effort: "high", function_tools: 1 },
      reproduced: true,
      error: "incompatible OpenAI endpoint, expected Responses",
    });
    expect(compareCapture(request, chat, responses)).toMatchObject({ reproduced: true, error: undefined });
  });
});
