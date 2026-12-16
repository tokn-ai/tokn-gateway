import { writeFileSync } from "node:fs";
import { parseArgs } from "node:util";

const usage = `Usage:
  bun scripts/codex-proxy/cli.ts [--config PATH] session [--split-host] [-- CODEX_ARGS...]
  bun scripts/codex-proxy/cli.ts [--config PATH] daemon start|restart
  bun scripts/codex-proxy/cli.ts daemon status|stop

session runs the interactive CLI with --no-daemon. Put Codex options after --.
--split-host sends model calls to the host in split-host.toml for this session.
daemon start keeps an existing daemon and its proxy. Restart affects all attached clients.
--config selects a Tokn gateway file. CODEX_HOME selects the shared daemon.
Set TOKN_GATEWAY_BIN or TOKN_CODEX_CMD to override the executable paths.`;

class UsageError extends Error {}

const proxyKeys = new Set([
  "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS",
  "CODEX_CA_CERTIFICATE", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE", "GIT_SSL_CAINFO",
]);

function proxyEnv(config?: string): Record<string, string> {
  const gateway = process.env.TOKN_GATEWAY_BIN || "tokn-gateway";
  const result = Bun.spawnSync(
    [gateway, ...(config ? ["--config", config] : []), "proxy", "env", "--shell", "sh"],
    { stdout: "pipe", stderr: "inherit" },
  );
  if (!result.success) {
    throw new Error("Could not load Tokn proxy settings. Check the gateway version and configure one forward_proxy listener.");
  }

  // Tokn prints literal export KEY=value lines. Never execute the output as shell code.
  const env: Record<string, string> = {};
  for (const line of result.stdout.toString().split(/\r?\n/)) {
    if (!line) continue;
    const entry = /^export ([A-Z_]+)=(.+)$/.exec(line);
    if (!entry || !proxyKeys.has(entry[1]) || Object.hasOwn(env, entry[1])) {
      throw new Error("Unexpected output from tokn-gateway proxy env.");
    }
    env[entry[1]] = entry[2];
  }
  if (!env.HTTPS_PROXY || !env.HTTP_PROXY || !env.NO_PROXY) {
    throw new Error("Incomplete output from tokn-gateway proxy env.");
  }
  // Keep inherited lowercase settings from pointing clients at a different proxy.
  return { ...env, https_proxy: env.HTTPS_PROXY, http_proxy: env.HTTP_PROXY, no_proxy: env.NO_PROXY };
}

function alreadyRunning(output: Buffer): boolean {
  try {
    return JSON.parse(output.toString())?.status === "alreadyRunning";
  } catch {
    // Preserve the native command's response even if a different CLI version prints text.
    return false;
  }
}

function runCodex(args: string[], proxy: Record<string, string> = {}): number {
  const command = process.env.TOKN_CODEX_CMD || "codex";
  const executable = Bun.which(command);
  if (!executable) throw new Error(`Cannot find Codex executable: ${command}`);
  const env = { ...process.env, ...proxy };
  const cmd = [executable, ...args];
  const starting = args[0] === "app-server" && args[1] === "daemon" && args[2] === "start";

  // Keep the TTY, signals and exit status with Codex when the OS supports execve.
  if (!starting && process.platform !== "win32" && process.execve) {
    process.execve(executable, cmd, env);
  }
  const result = Bun.spawnSync(cmd, {
    env, stdin: "inherit", stdout: starting ? "pipe" : "inherit", stderr: "inherit",
  });
  if (result.stdout) {
    writeFileSync(1, result.stdout);
    if (result.success && alreadyRunning(result.stdout)) {
      console.error("Codex is already running. Its proxy is unchanged. Use daemon restart only after active work finishes.");
    }
  }
  return result.exitCode ?? 1;
}

function main(argv: string[]): number {
  const separator = argv.indexOf("--");
  const forwarded = separator < 0 ? [] : argv.slice(separator + 1);
  const { values, positionals } = parseArgs({
    args: separator < 0 ? argv : argv.slice(0, separator),
    options: {
      config: { type: "string" },
      "split-host": { type: "boolean" },
      help: { type: "boolean", short: "h" },
    },
    allowPositionals: true,
  });
  if (values.help) {
    console.log(usage);
    return 0;
  }
  if (values.config === "") throw new UsageError("--config requires a file path.");
  const [command, action] = positionals;
  if (command === "session" && positionals.length === 1) {
    for (const arg of forwarded) {
      if (arg === "--") break;
      if (["--remote", "agents", "app-server", "remote-control"].includes(arg) || arg.startsWith("--remote=")) {
        throw new UsageError("session is for an isolated interactive CLI. Use daemon for shared sessions.");
      }
    }
    const env = proxyEnv(values.config);
    const args = ["--no-daemon"];
    if (values["split-host"]) {
      if (!env.CODEX_CA_CERTIFICATE) throw new Error("--split-host requires a TLS interception rule. See split-host.toml.");
      args.push("-c", 'model_provider="openai"', "-c", 'openai_base_url="https://codex.tokn.invalid"');
    }
    return runCodex([...args, ...forwarded], env);
  }
  if (command === "daemon" && positionals.length === 2 && separator < 0) {
    if (values["split-host"]) {
      throw new UsageError("For a shared daemon set openai_base_url in Codex config.toml. See split-host.toml.");
    }
    if (action === "start" || action === "restart") {
      return runCodex(["app-server", "daemon", action], proxyEnv(values.config));
    }
    if (action === "status" || action === "stop") {
      if (values.config) throw new UsageError("Use CODEX_HOME to select the daemon. --config selects a gateway file.");
      return runCodex(["app-server", "daemon", action === "status" ? "version" : "stop"]);
    }
  }
  throw new UsageError(usage);
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = error instanceof UsageError ? 64 : 1;
}
