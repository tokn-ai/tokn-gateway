import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { proxy, run } from "./fixture";

test("help works without either executable", async () => {
  const result = await run(["--help"], { TOKN_GATEWAY_BIN: "unavailable", TOKN_CODEX_CMD: "unavailable" });
  expect(result.code).toBe(0);
  expect(result.stdout).toContain("daemon start|restart");
});

test("session keeps Codex arguments and proxy values literal and returns the Codex exit code", async () => {
  const ca = "/path with spaces/a=b/$(touch unexpected).crt";
  const args = ["--model", "gpt-5", "--config", "opt=true", "private prompt; echo $HOME"];
  const result = await run(["--config", "proxy path.toml", "codex", "--", ...args], {
    EXPORTS: proxy + "\nexport CODEX_CA_CERTIFICATE=" + ca,
    AGENT_EXIT: "17",
  });
  expect(result.gateway).toEqual(["--config", "proxy path.toml", "proxy", "env", "--shell", "sh"]);
  expect(result.calls).toMatchObject([{
    args: ["--no-daemon", ...args],
    HTTPS_PROXY: "http://127.0.0.1:4142",
    https_proxy: "http://127.0.0.1:4142",
    NO_PROXY: "localhost,127.0.0.1,::1",
    no_proxy: "localhost,127.0.0.1,::1",
    CODEX_CA_CERTIFICATE: ca,
    CODEX_HOME: result.home,
  }]);
  expect(result.code).toBe(17);
  expect(result.stderr).not.toContain("private prompt");
  expect(result.commandExpanded).toBe(false);
});

test("split-host uses the intercepted model host from the gateway example for this session only", async () => {
  const example = Bun.TOML.parse(readFileSync(join(import.meta.dir, "../examples/codex-split-host.toml"), "utf8"));
  expect(example).toMatchObject({
    listeners: { codex_proxy: { default_connect: "tunnel" } },
    connect_rules: [{ action: "intercept", hosts: ["codex.tokn.invalid"] }],
  });
  const result = await run(["codex", "--split-host"], { EXPORTS: proxy + "\nexport CODEX_CA_CERTIFICATE=/ca.pem" });
  expect(result.code).toBe(0);
  expect(result.calls[0].args).toEqual([
    "--no-daemon", "-c", 'model_provider="openai"', "-c", 'openai_base_url="https://codex.tokn.invalid"',
  ]);
});

test("start preserves the daemon response and warns when the old environment is still in use", async () => {
  const output = JSON.stringify({ status: "alreadyRunning", backend: "pid" });
  const result = await run(["codex", "daemon", "start"], { OUTPUT: output });
  expect(result.code, result.stderr).toBe(0);
  expect(result.stdout).toBe(output + "\n");
  expect(result.stderr).toContain("proxy is unchanged");
  expect(result.calls).toHaveLength(1);
  expect(result.calls[0].args).toEqual(["app-server", "daemon", "start"]);
  expect(result.calls[0].HTTPS_PROXY).toBe("http://127.0.0.1:4142");
});

test("a failed start returns the original output and exit code", async () => {
  const result = await run(["codex", "daemon", "start"], { OUTPUT: "startup failed", AGENT_EXIT: "2" });
  expect(result.code).toBe(2);
  expect(result.stdout).toBe("startup failed\n");
  expect(result.stderr).not.toContain("already running");
  expect(result.calls).toHaveLength(1);
});

test("explicit restart receives the proxy environment", async () => {
  const result = await run(["codex", "daemon", "restart"]);
  expect(result.calls[0].args).toEqual(["app-server", "daemon", "restart"]);
  expect(result.calls[0].HTTPS_PROXY).toBe("http://127.0.0.1:4142");
});

for (const [action, verb] of [["status", "version"], ["stop", "stop"]]) {
  test(`daemon ${action} works without a gateway`, async () => {
    const result = await run(["codex", "daemon", action], { GATEWAY_EXIT: "1" });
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
  test(`${name} prevents even an explicit restart`, async () => {
    const result = await run(["codex", "daemon", "restart"], env);
    expect(result.code).not.toBe(0);
    expect(result.calls).toEqual([]);
  });
}

test("split-host requires a CA supplied by Tokn", async () => {
  const result = await run(["codex", "--split-host"], { CODEX_CA_CERTIFICATE: "/old.pem" });
  expect(result.code).not.toBe(0);
  expect(result.calls).toEqual([]);
});

for (const args of [
  ["codex", "--", "--remote=unix://"],
  ["codex", "--", "agents"],
  ["codex", "--", "app-server", "daemon", "restart"],
  ["--config", "other.toml", "codex", "daemon", "stop"],
  ["codex", "daemon", "start", "--split-host"],
  ["codex", "daemon", "restart", "--", "--help"],
  ["codex", "daemon", "unknown"],
  ["opencode", "--split-host"],
  ["opencode", "--", "run", "--attach=http://127.0.0.1"],
  ["opencode", "--via", "api", "service", "start"],
  ["opencode", "--via", "proxy", "--profile", "test"],
  ["codex", "--via", "api", "--split-host"],
  ["models", "--api-url", "http://localhost:4141/v1", "--profile", "default"],
]) {
  test(`rejects incompatible arguments before launching anything: ${args.join(" ")}`, async () => {
    const result = await run(args);
    expect(result.code).toBe(64);
    expect(result.gateway).toBeNull();
    expect(result.calls).toEqual([]);
  });
}

test("OpenCode uses the standalone flag when the executable advertises it", async () => {
  const result = await run(["opencode", "--", "run", "hello world"], {
    AGENT_HELP: "opencode service\n  --standalone  private service",
    EXPORTS: proxy + "\nexport NODE_EXTRA_CA_CERTS=/proxy/ca.crt",
  });
  expect(result.code).toBe(0);
  expect(result.calls).toMatchObject([{
    args: ["--standalone", "run", "hello world"],
    HTTPS_PROXY: "http://127.0.0.1:4142",
    NODE_EXTRA_CA_CERTS: "/proxy/ca.crt",
  }]);
});

test("older OpenCode runs directly and never receives a Codex option", async () => {
  const result = await run(["opencode", "--", "--model", "openai/gpt-5"]);
  expect(result.code).toBe(0);
  expect(result.calls[0].args).toEqual(["--model", "openai/gpt-5"]);
  expect(result.calls[0].OPENCODE_CONFIG_CONTENT).toBeUndefined();
});

test("OpenCode cannot silently attach to a shared service when standalone is unavailable", async () => {
  const result = await run(["opencode"], { AGENT_HELP: "opencode service" });
  expect(result.code).not.toBe(0);
  expect(result.calls).toEqual([]);
});

test("foreground serve preserves server options and does not start a managed service", async () => {
  const result = await run(["opencode", "serve", "--", "--port", "4512"]);
  expect(result.calls[0].args).toEqual(["serve", "--port", "4512"]);
});

test("SIGTERM reaches the foreground server and preserves its exit status", async () => {
  const result = await run(["opencode", "serve"], { TEST_SIGNAL: "1" });
  expect(result.code, result.stderr).toBe(42);
});

test("native prompts and model values may use words that also name lifecycle commands", async () => {
  const codex = await run(["codex", "--", "exec", "agents"]);
  expect(codex.calls[0].args).toEqual(["--no-daemon", "exec", "agents"]);
  const opencode = await run(["opencode", "--", "run", "--model", "serve", "service"]);
  expect(opencode.calls[0].args).toEqual(["run", "--model", "serve", "service"]);
});

test("explicit service start uses only the startup environment", async () => {
  const result = await run(["opencode", "service", "start"], { AGENT_HELP: "opencode service" });
  expect(result.calls).toHaveLength(1);
  expect(result.calls[0].args).toEqual(["service", "start"]);
  expect(result.calls[0].HTTPS_PROXY).toBe("http://127.0.0.1:4142");
});

test("older OpenCode service start explains the foreground option", async () => {
  const result = await run(["opencode", "service", "start"]);
  expect(result.code).toBe(64);
  expect(result.stderr).toContain("opencode serve");
  expect(result.calls).toEqual([]);
});

test("status targets the native process without loading a gateway", async () => {
  const codex = await run(["codex", "status"]);
  expect(codex.calls[0].args).toEqual(["app-server", "daemon", "version"]);
  expect(codex.gateway).toBeNull();
  const managed = await run(["opencode", "status"], { AGENT_HELP: "opencode service" });
  expect(managed.calls[0].args).toEqual(["service", "status"]);
  expect(managed.gateway).toBeNull();
  const classic = await run(["opencode", "status"]);
  expect(classic.stdout).toContain("foreground");
  expect(classic.calls).toEqual([]);
});

test("proxy doctor reads the gateway configuration without materializing a CA", async () => {
  const result = await run(["doctor"]);
  expect(result.code, result.stderr).toBe(0);
  expect(result.gateway).toEqual(["config", "list"]);
  expect(result.stdout).toContain("127.0.0.1:4142");
  expect(result.calls).toEqual([]);
});

test("a protected proxy cannot restart a daemon with unusable settings", async () => {
  const result = await run(["codex", "daemon", "restart"], {
    SETTINGS: 'schema_version=2\n[listeners.proxy]\nkind="forward_proxy"\nbind="127.0.0.1:4142"\nclient_auth="local_keys"',
  });
  expect(result.code).toBe(1);
  expect(result.stderr).toContain("proxy CONNECT");
  expect(result.gateway).toEqual(["config", "list"]);
  expect(result.calls).toEqual([]);
});
