import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const cli = join(import.meta.dir, "cli.ts");
const proxy = [
  "export HTTPS_PROXY=http://127.0.0.1:4142",
  "export HTTP_PROXY=http://127.0.0.1:4142",
  "export NO_PROXY=localhost,127.0.0.1,::1",
].join("\n");
let dir: string;

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "tokn-codex-test-"));
  // Replace both binaries. Tests must never attach to a developer's actual daemon.
  writeFileSync(join(dir, "gateway"), `#!${process.execPath}
await Bun.write("gateway.json", JSON.stringify(process.argv.slice(2)));
console.log(process.env.EXPORTS);
process.exitCode = Number(process.env.GATEWAY_EXIT ?? 0);
`, { mode: 0o700 });
  writeFileSync(join(dir, "codex"), `#!${process.execPath}
import { appendFileSync } from "node:fs";
const { HTTPS_PROXY, https_proxy, NO_PROXY, no_proxy, CODEX_CA_CERTIFICATE, CODEX_HOME } = process.env;
appendFileSync("calls.jsonl", JSON.stringify({
  args: process.argv.slice(2), HTTPS_PROXY, https_proxy, NO_PROXY, no_proxy, CODEX_CA_CERTIFICATE, CODEX_HOME
}) + "\\n");
console.log(process.env.OUTPUT ?? "ok");
process.exitCode = Number(process.env.CODEX_EXIT ?? 0);
`, { mode: 0o700 });
});

afterEach(() => rmSync(dir, { recursive: true, force: true }));

function run(args: string[], env: Record<string, string> = {}) {
  const result = Bun.spawnSync([process.execPath, "--no-env-file", cli, ...args], {
    cwd: dir,
    env: {
      HOME: dir,
      CODEX_HOME: join(dir, "codex home"),
      TOKN_GATEWAY_BIN: join(dir, "gateway"),
      TOKN_CODEX_CMD: join(dir, "codex"),
      PATH: dir,
      https_proxy: "http://previous.invalid",
      no_proxy: "*",
      EXPORTS: proxy,
      ...env,
    },
  });
  const calls = join(dir, "calls.jsonl");
  return {
    code: result.exitCode,
    stdout: result.stdout.toString(),
    stderr: result.stderr.toString(),
    calls: existsSync(calls) ? readFileSync(calls, "utf8").trim().split("\n").map(line => JSON.parse(line)) : [],
    gateway: existsSync(join(dir, "gateway.json")) ? JSON.parse(readFileSync(join(dir, "gateway.json"), "utf8")) : null,
  };
}

test("help works without either executable", () => {
  const result = run(["--help"], { TOKN_GATEWAY_BIN: "unavailable", TOKN_CODEX_CMD: "unavailable" });
  expect(result.code).toBe(0);
  expect(result.stdout).toContain("daemon start|restart");
});

test("session keeps Codex arguments and proxy values literal and returns the Codex exit code", () => {
  const ca = "/path with spaces/a=b/$(touch unexpected).crt";
  const args = ["--model", "gpt-5", "--config", "opt=true", "private prompt; echo $HOME"];
  const result = run(["--config", "proxy path.toml", "session", "--", ...args], {
    EXPORTS: proxy + "\nexport CODEX_CA_CERTIFICATE=" + ca,
    CODEX_EXIT: "17",
  });
  expect(result.gateway).toEqual(["--config", "proxy path.toml", "proxy", "env", "--shell", "sh"]);
  expect(result.calls).toEqual([{
    args: ["--no-daemon", ...args],
    HTTPS_PROXY: "http://127.0.0.1:4142",
    https_proxy: "http://127.0.0.1:4142",
    NO_PROXY: "localhost,127.0.0.1,::1",
    no_proxy: "localhost,127.0.0.1,::1",
    CODEX_CA_CERTIFICATE: ca,
    CODEX_HOME: join(dir, "codex home"),
  }]);
  expect(result.code).toBe(17);
  expect(result.stderr).not.toContain("private prompt");
  expect(existsSync(join(dir, "unexpected"))).toBe(false);
});

test("split-host uses the intercepted model host from the gateway example for this session only", () => {
  const example = Bun.TOML.parse(readFileSync(join(import.meta.dir, "split-host.toml"), "utf8"));
  expect(example).toMatchObject({
    listeners: { codex_proxy: { default_connect: "tunnel" } },
    connect_rules: [{ action: "intercept", hosts: ["codex.tokn.invalid"] }],
  });
  const result = run(["session", "--split-host"], { EXPORTS: proxy + "\nexport CODEX_CA_CERTIFICATE=/ca.pem" });
  expect(result.code).toBe(0);
  expect(result.calls[0].args).toEqual([
    "--no-daemon", "-c", 'model_provider="openai"', "-c", 'openai_base_url="https://codex.tokn.invalid"',
  ]);
});

test("start preserves the daemon response and warns when the old environment is still in use", () => {
  const output = JSON.stringify({ status: "alreadyRunning", backend: "pid" });
  const result = run(["daemon", "start"], { OUTPUT: output });
  expect(result.code, result.stderr).toBe(0);
  expect(result.stdout).toBe(output + "\n");
  expect(result.stderr).toContain("proxy is unchanged");
  expect(result.calls).toHaveLength(1);
  expect(result.calls[0].args).toEqual(["app-server", "daemon", "start"]);
  expect(result.calls[0].HTTPS_PROXY).toBe("http://127.0.0.1:4142");
});

test("a failed start returns the original output and exit code", () => {
  const result = run(["daemon", "start"], { OUTPUT: "startup failed", CODEX_EXIT: "2" });
  expect(result.code).toBe(2);
  expect(result.stdout).toBe("startup failed\n");
  expect(result.stderr).not.toContain("already running");
  expect(result.calls).toHaveLength(1);
});

test("explicit restart receives the proxy environment", () => {
  const result = run(["daemon", "restart"]);
  expect(result.calls[0].args).toEqual(["app-server", "daemon", "restart"]);
  expect(result.calls[0].HTTPS_PROXY).toBe("http://127.0.0.1:4142");
});

for (const [action, verb] of [["status", "version"], ["stop", "stop"]]) {
  test(`daemon ${action} works without a gateway`, () => {
    const result = run(["daemon", action], { GATEWAY_EXIT: "1" });
    expect(result.gateway).toBeNull();
    expect(result.calls[0].args).toEqual(["app-server", "daemon", verb]);
    expect(result.calls[0].https_proxy).toBe("http://previous.invalid");
  });
}

for (const [name, env] of Object.entries<Record<string, string>>({
  "failed gateway": { GATEWAY_EXIT: "1" },
  "missing keys": { EXPORTS: "export NO_PROXY=localhost" },
  "unexpected key": { EXPORTS: proxy + "\nexport PATH=/elsewhere" },
  "duplicate key": { EXPORTS: proxy + "\nexport HTTPS_PROXY=http://other.invalid" },
})) {
  test(`${name} prevents even an explicit restart`, () => {
    const result = run(["daemon", "restart"], env);
    expect(result.code).not.toBe(0);
    expect(result.calls).toEqual([]);
  });
}

test("split-host requires a CA supplied by Tokn", () => {
  const result = run(["session", "--split-host"], { CODEX_CA_CERTIFICATE: "/old.pem" });
  expect(result.code).not.toBe(0);
  expect(result.calls).toEqual([]);
});

for (const args of [
  ["session", "--", "--remote=unix://"],
  ["session", "--", "agents"],
  ["session", "--", "app-server", "daemon", "restart"],
  ["--config", "other.toml", "daemon", "stop"],
  ["daemon", "start", "--split-host"],
  ["daemon", "restart", "--", "--help"],
  ["daemon", "unknown"],
]) {
  test(`rejects incompatible arguments before launching anything: ${args.join(" ")}`, () => {
    const result = run(args);
    expect(result.code).toBe(64);
    expect(result.gateway).toBeNull();
    expect(result.calls).toEqual([]);
  });
}
