import { claudeCode } from "./claude_code";
import { codex } from "./codex";
import { dsh } from "./dsh";
import { opencode } from "./opencode";
import { pi } from "./pi";
import { zcode } from "./zcode";
import type { AgentAdapter } from "./types";

type RegisteredAdapter = AgentAdapter | typeof zcode;

const adapters = new Map<string, RegisteredAdapter>([
  [codex.id, codex],
  [claudeCode.id, claudeCode],
  [opencode.id, opencode],
  [pi.id, pi],
  [dsh.id, dsh],
  [zcode.id, zcode],
]);

export function resolveAgent(id: string): RegisteredAdapter {
  const adapter = adapters.get(id);
  if (!adapter) throw new Error(`Unsupported agent-test adapter '${id}' (available: ${[...adapters.keys()].join(", ")})`);
  return adapter;
}

export type { AgentAdapter, PreparedAgentTest, AgentTestCase, AgentTestOutput, AgentTestResult, AgentTestToolCall } from "./types";
