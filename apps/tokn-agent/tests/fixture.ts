import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const cli = join(import.meta.dir, "../src/cli.ts");
export const proxy = [
  "export HTTPS_PROXY=http://127.0.0.1:4142",
  "export HTTP_PROXY=http://127.0.0.1:4142",
  "export NO_PROXY=localhost,127.0.0.1,::1",
].join("\n");

export async function run(args: string[], env: Record<string, string> = {}) {
  const dir = mkdtempSync(join(tmpdir(), "tokn-agent-test-"));
  const home = join(dir, "codex home");
  try {
    // No executable in these tests can attach to a developer's daemon or access their agent files.
    writeFileSync(join(dir, "gateway"), `#!${process.execPath}
await Bun.write("gateway.json", JSON.stringify(process.argv.slice(2)));
console.log(process.argv.at(-1) === "list" ? process.env.SETTINGS : process.env.EXPORTS);
process.exitCode = Number(process.env.GATEWAY_EXIT ?? 0);
`, { mode: 0o700 });
    writeFileSync(join(dir, "agent"), `#!${process.execPath}
import { appendFileSync } from "node:fs";
const args = process.argv.slice(2);
if (args.length === 1 && args[0] === "--help") {
  console.log(process.env.AGENT_HELP ?? "opencode serve");
} else if (args.length === 1 && args[0] === "--version") {
  console.log("1.0-test");
} else {
  const { HTTPS_PROXY, https_proxy, NO_PROXY, no_proxy, CODEX_CA_CERTIFICATE, CODEX_HOME,
    NODE_EXTRA_CA_CERTS, OPENCODE_CONFIG_CONTENT, TOKN_API_KEY } = process.env;
  appendFileSync("calls.jsonl", JSON.stringify({
    args, HTTPS_PROXY, https_proxy, NO_PROXY, no_proxy, CODEX_CA_CERTIFICATE, CODEX_HOME,
    NODE_EXTRA_CA_CERTS, OPENCODE_CONFIG_CONTENT, usesKey: TOKN_API_KEY === "fixture-key"
  }) + "\\n");
  if (process.env.TEST_SIGNAL) {
    process.on("SIGTERM", () => process.exit(42));
    setTimeout(() => process.exit(1), 2500);
    await Bun.write("ready", "running");
  } else {
    console.log(process.env.OUTPUT ?? "ok");
    process.exitCode = Number(process.env.AGENT_EXIT ?? 0);
  }
}
`, { mode: 0o700 });
    const proc = Bun.spawn([process.execPath, "--no-env-file", cli, ...args], {
      cwd: dir,
      env: {
        HOME: dir,
        CODEX_HOME: home,
        TOKN_GATEWAY_BIN: join(dir, "gateway"),
        TOKN_CODEX_CMD: join(dir, "agent"),
        TOKN_OPENCODE_CMD: join(dir, "agent"),
        PATH: dir,
        https_proxy: "http://previous.invalid",
        no_proxy: "*",
        SETTINGS: 'schema_version=2\n[listeners.proxy]\nkind="forward_proxy"\nbind="127.0.0.1:4142"\nclient_auth="none"',
        EXPORTS: proxy,
        ...env,
      },
      stderr: "pipe",
      stdout: "pipe",
      stdin: "ignore",
      timeout: 5_000,
    });
    if (env.TEST_SIGNAL) {
      while (!existsSync(join(dir, "ready")) && proc.exitCode === null && !proc.signalCode) await Bun.sleep(10);
      if (existsSync(join(dir, "ready"))) proc.kill("SIGTERM");
    }
    const [stdout, stderr, code] = await Promise.all([
      new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited,
    ]);
    const calls = join(dir, "calls.jsonl");
    return {
      home, code, stdout, stderr,
      commandExpanded: existsSync(join(dir, "unexpected")),
      calls: existsSync(calls) ? readFileSync(calls, "utf8").trim().split("\n").map(line => JSON.parse(line)) : [],
      gateway: existsSync(join(dir, "gateway.json")) ? JSON.parse(readFileSync(join(dir, "gateway.json"), "utf8")) : null,
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
