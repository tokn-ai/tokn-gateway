import type { AgentTestCase } from "./agents";

const base = { mode: "api", model: "gpt-6.2-sol", base_path: "/v1", probe: "read_tool" } as const;

export const regressionCases: AgentTestCase[] = [
  { ...base, id: "opencode-tools", agent: "opencode", api: "chat_completions" },
  { ...base, id: "pi-tools", agent: "pi", api: "chat_completions" },
  { ...base, id: "dsh-text", agent: "dsh", api: "chat_completions", probe: "text" },
  { ...base, id: "codex-responses", agent: "codex", api: "responses", reasoning_effort: "high" },
  { ...base, id: "claude-code-messages", agent: "claude-code", api: "messages" },
  { ...base, id: "zcode-luna-high", agent: "zcode", api: "chat_completions", model: "gpt-6-luna", reasoning_effort: "high" },
  { ...base, id: "zcode-luna-none", agent: "zcode", api: "chat_completions", model: "gpt-6-luna", reasoning_effort: "none" },
];

// A synthetic transcript with the request shape observed during ZCode compaction.
// The text and tool schema are fixtures. They contain no recorded session data.
export const zcodeCompaction = {
  endpoint: "chat_completions",
  headers: [],
  body: {
    model: "gpt-6.2-sol",
    messages: [
      { role: "user", content: "Read the fixture." },
      { role: "assistant", tool_calls: [{
        id: "call_read", type: "function", function: { name: "Read", arguments: '{"file_path":"/agent-test/tool-fixture.txt"}' },
      }] },
      { role: "tool", tool_call_id: "call_read", content: "fixture read" },
      { role: "user", content: "Your task is to create a detailed summary of the conversation so far, including code patterns, and architectural decisions. Use <analysis> and <summary>." },
    ],
    reasoning_effort: "high",
    reasoning: { effort: "high" },
    thinking: { type: "enabled" },
    enable_thinking: true,
    stream: true,
    stream_options: { include_usage: true },
    tool_choice: "auto",
    tools: [{ type: "function", function: { name: "Read", parameters: {
      type: "object", properties: { file_path: { type: "string" } }, required: ["file_path"],
    } } }],
  },
} as const;
