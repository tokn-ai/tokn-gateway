import { randomUUID } from "node:crypto";
import { mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { repoRoot } from "../runtime";
import { resolveAgent, type AgentTestCase } from "./agents";
import { checked, directNetworkEnv, type ContainerEngine } from "./engine";
import { zcodeCompaction } from "./regression-cases";

type Body = Record<string, unknown>;
type Capture = { endpoint: string; headers: readonly string[]; body: Body };
type DryRun = { provider: string; upstream_endpoint: string; body: Body; request_classification?: { purpose: string } };

const captureImage = "oven/bun:1.3.13-alpine";
const config = `schema_version = 2
[defaults]
[service.persistence]
enabled = false
[service.models]
enabled = false
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
`;
const auth = "version: 1\naccounts:\n- id: fixture\n  provider: openai\n  api_key: offline-fixture\n";
const extraChatReasoning = ["thinking", "enable_thinking", "reasoning"];
const extraResponsesReasoning = ["thinking", "enable_thinking", "reasoning_effort"];

function record(value: unknown): Body {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? value as Body : {};
}

function summarize(endpoint: string, body: Body) {
  const tools = Array.isArray(body.tools) ? body.tools : [];
  const functionTools = tools.filter((tool) => {
    const { type, name, input_schema } = record(tool);
    return type === "function" || (endpoint === "messages" && (type === undefined || type === "custom") &&
      typeof name === "string" && input_schema !== undefined);
  });
  return {
    model: body.model,
    reasoning_effort: body.reasoning_effort ?? record(body.reasoning).effort ?? record(body.output_config).effort ?? null,
    function_tools: functionTools.length,
    extra_chat_reasoning: endpoint === "chat_completions" ? extraChatReasoning.filter((field) => field in body) : [],
    streaming: body.stream === true,
  };
}

function legacyChatRejectsTools(request: ReturnType<typeof summarize>): boolean {
  return request.function_tools > 0 && (request.model === "gpt-6.2-sol" ||
    (request.model === "gpt-6-luna" && request.reasoning_effort === "high"));
}

export function compareCapture(request: Capture, baseline: DryRun, current: DryRun) {
  const inbound = { endpoint: request.endpoint, ...summarize(request.endpoint, request.body) };
  const upstream = (result: DryRun) => ({ endpoint: result.upstream_endpoint, ...summarize(result.upstream_endpoint, result.body) });
  const before = upstream(baseline);
  const after = upstream(current);
  const reproduced = baseline.provider === "openai" && before.endpoint === "chat_completions" && (
    before.extra_chat_reasoning.length > 0 || legacyChatRejectsTools(before)
  );
  let error: string | undefined;
  if (current.provider !== "openai") error = "dry run did not choose OpenAI";
  else if (after.endpoint !== "responses") error = "incompatible OpenAI endpoint, expected Responses";
  else if (after.function_tools !== inbound.function_tools) error = "function tools changed";
  else if (after.reasoning_effort !== inbound.reasoning_effort) error = "reasoning effort changed";
  else if (extraResponsesReasoning.some((field) => field in current.body)) {
    error = "non-Responses reasoning fields leaked into Responses";
  } else if (request.endpoint === "messages" && ["context_management", "output_config"].some((field) => field in current.body)) {
    error = "Messages fields leaked into Responses";
  } else if (request.endpoint === "chat_completions" && "stream_options" in current.body) {
    error = "Chat Completions stream options leaked into Responses";
  } else if (after.streaming !== inbound.streaming) error = "streaming changed";
  return { inbound, before, after, reproduced, error };
}

function bind(source: string, destination: string): string[] {
  const path = realpathSync(source);
  if (path.includes(",")) throw new Error("Container bind paths cannot contain commas");
  return ["--mount", `type=bind,src=${path},dst=${destination},readonly`];
}

function write(path: string, content: string): void {
  writeFileSync(path, content, { mode: 0o600, flag: "wx" });
}

async function captureAgent(engine: ContainerEngine, testCase: AgentTestCase, directory: string, signal?: AbortSignal): Promise<Capture> {
  const adapter = resolveAgent(testCase.agent);
  const prepared = adapter.prepare(testCase, { router_url: "http://127.0.0.1:4141" });
  for (const file of prepared.files) write(join(directory, file.path), file.content);
  const id = `tokn-regression-${randomUUID()}`;
  const agent = `${id}-agent`;
  try {
    await checked(engine, ["run", "--pull=never", "--log-driver=json-file", "-d", "--name", id, "--network", "none",
      ...bind(join(repoRoot, "scripts/docker/agent-tests/capture.ts"), "/capture.ts"), captureImage, "bun", "/capture.ts",
    ], { signal });
    await checked(engine, ["exec", id, "bun", "-e", `
      for (let i = 0; i < 50; i++) {
        if (await fetch("http://127.0.0.1:4141/ready").then(r => r.ok, () => false)) process.exit(0);
        await Bun.sleep(100);
      }
      process.exit(1);
    `], { signal });
    const output = await engine.run(["run", "--pull=never", "--log-driver=json-file", "--rm", "--name", agent,
      "--network", `container:${id}`, ...directNetworkEnv,
      "--env", "TOKN_AGENT_TEST_API_KEY=offline-fixture", "--env", "DISABLE_TELEMETRY=1",
      ...Object.entries(prepared.environment).flatMap(([key, value]) => ["--env", `${key}=${value}`]),
      ...bind(directory, "/agent-test"), "--tmpfs", "/workspace:rw", "--workdir", prepared.working_dir,
      adapter.image, ...prepared.command,
    ], { timeout_ms: 60_000, signal });
    write(join(directory, "stdout.log"), output.stdout);
    write(join(directory, "stderr.log"), output.stderr);
    const capture = (await checked(engine, ["logs", id], { signal })).trim().split("\n")[0];
    if (!capture) throw new Error(`agent sent no model request (exit ${output.exit_code}); see ${directory}`);
    const request: Capture = JSON.parse(capture);
    if (request.endpoint !== testCase.api || request.body.model !== testCase.model) {
      throw new Error("agent sent an unexpected endpoint or model");
    }
    const inbound = summarize(request.endpoint, request.body);
    if (testCase.probe === "read_tool" && inbound.function_tools === 0) {
      throw new Error("agent did not advertise any function tools");
    }
    if (testCase.agent === "zcode" && inbound.reasoning_effort !== testCase.reasoning_effort) {
      throw new Error("ZCode sent an unexpected reasoning effort");
    }
    return request;
  } finally {
    await engine.run(["rm", "-f", agent, id]);
  }
}

async function replay(engine: ContainerEngine, image: string, fixtures: string, path: string, request: Capture, signal?: AbortSignal): Promise<DryRun> {
  const output = await checked(engine, ["run", "--pull=never", "--log-driver=json-file", "--rm", "--network", "none", ...directNetworkEnv,
    "--env", "RUST_LOG=warn", "--env", "NO_COLOR=1",
    ...bind(fixtures, "/fixture"), ...bind(join(fixtures, "auth.yaml"), "/root/.tokn/router/auth.yaml"),
    ...bind(path, "/request.json"), image, "--config", "/fixture/config.toml", "smoke", "send",
    "--provider", "openai", "--endpoint", request.endpoint.replaceAll("_", "-"),
    "--body-file", "/request.json", "--dry-run", "--format", "json",
    ...request.headers.flatMap((header) => ["--header", header]),
  ], { signal });
  return JSON.parse(output);
}

export async function runRegression(engine: ContainerEngine, options: {
  baseline: string;
  gateway: string;
  output_dir: string;
  cases: AgentTestCase[];
  include_compaction: boolean;
  signal?: AbortSignal;
}): Promise<boolean> {
  const directory = resolve(options.output_dir);
  mkdirSync(directory, { mode: 0o700 });
  const fixtures = join(directory, "fixtures");
  mkdirSync(fixtures, { mode: 0o700 });
  write(join(fixtures, "config.toml"), config);
  write(join(fixtures, "auth.yaml"), auth);

  const results = [];
  const cases: [string, AgentTestCase | null][] = options.cases.map((testCase) => [testCase.id, testCase]);
  if (options.include_compaction) cases.unshift(["zcode-compaction-fixture", null]);
  for (const [id, testCase] of cases) {
    options.signal?.throwIfAborted();
    const caseDir = join(directory, id);
    mkdirSync(caseDir, { mode: 0o700 });
    try {
      const request = testCase ? await captureAgent(engine, testCase, caseDir, options.signal) : zcodeCompaction;
      const path = join(caseDir, "request.json");
      write(path, `${JSON.stringify(request.body, null, 2)}\n`);
      const baseline = await replay(engine, options.baseline, fixtures, path, request, options.signal);
      const current = await replay(engine, options.gateway, fixtures, path, request, options.signal);
      const { error, ...result } = compareCapture(request, baseline, current);
      if (!testCase && current.request_classification?.purpose !== "compaction") throw new Error("fixture was not classified as compaction");
      if (!testCase && !result.reproduced) throw new Error("baseline did not reproduce the compaction routing failure");
      results.push({ id, ...result, ...(error ? { error } : {}) });
      console.log(`${id}: ${error ?? (result.reproduced ? "baseline reproduced, fixed gateway passed" : "baseline did not reproduce")}`);
    } catch (cause) {
      const error = cause instanceof Error ? cause.message : String(cause);
      results.push({ id, error });
      console.error(`${id}: ${error}`);
    }
  }
  write(join(directory, "report.json"), `${JSON.stringify({ baseline: options.baseline, gateway: options.gateway, results }, null, 2)}\n`);
  return results.every((result) => !("error" in result));
}
