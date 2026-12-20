#!/usr/bin/env -S bun --no-env-file
import { parseArgs } from "node:util";
import { codex, daemon } from "./agents/codex";
import { opencode, service } from "./agents/opencode";
import { apiTarget, discoverModels, proxyListener } from "./gateway";
import { executable, probe, UsageError, type Agent } from "./process";
import { prepare, type Options } from "./session";

const usage = `Usage:
  tokn-agent codex|opencode [--via proxy|api] [OPTIONS] [-- AGENT_ARGS...]
  tokn-agent opencode serve [--via proxy|api] [OPTIONS] [-- SERVER_ARGS...]
  tokn-agent codex|opencode status
  tokn-agent codex daemon start|restart|status|stop
  tokn-agent opencode service start|restart|status|stop
  tokn-agent models [--config PATH] [--profile NAME]
  tokn-agent models --api-url URL
  tokn-agent doctor [--via proxy|api] [OPTIONS]

Normal launches use the proxy and run separately from shared services.
  --config PATH     Tokn gateway configuration for this launch
  --profile NAME    Existing API profile (default: default)
  --api-url URL     Full API mount instead of local config, e.g. http://127.0.0.1:4141/v1
  --model ID        Select a gateway model for API mode (default: first listed)
  --split-host      Codex proxy only. See examples/codex-split-host.toml
  --                Forward all remaining arguments to the agent

Set TOKN_API_KEY for authenticated API access. Shared service start and restart
use proxy settings. Restart affects all clients. Use --help for this summary.`;

async function doctor(options: Options): Promise<number> {
  let found = false;
  for (const name of ["codex", "opencode"] as const) {
    try {
      const command = executable(name);
      console.log(`${name} ${probe(command, "--version").split("\n")[0]} (${command})`);
      found = true;
    } catch (error) {
      console.log(error instanceof Error ? error.message : String(error));
    }
  }
  if (options.via === "api") {
    const api = apiTarget(options);
    const models = await discoverModels(api);
    const source = options.apiUrl ? "Assumed endpoints" : "Configured endpoints";
    console.log(`API ${api.baseUrl} returned ${models.length} models. ${source}: ${api.endpoints.join(", ") || "none"}`);
  } else {
    // Reading the config avoids creating a local CA as a side effect of diagnostics.
    const proxy = proxyListener(options.config);
    console.log(`Configured proxy ${proxy.bind} (client_auth = ${proxy.client_auth})`);
  }
  return found ? 0 : 1;
}

function checkForwarded(agent: Agent, args: string[]) {
  const commands = agent === "codex" ? ["agents", "app-server", "remote-control"] : ["attach", "service", "serve"];
  const connections = agent === "codex" ? ["--remote"] : ["--server", "--attach"];
  const end = args.indexOf("--");
  const options = end < 0 ? args : args.slice(0, end);
  // Later positional values are often prompts, model names or paths.
  if (commands.includes(args[0]) || options.some(arg => connections.includes(arg.split("=", 1)[0]))) {
    throw new UsageError(`Use the explicit ${agent} lifecycle commands for a shared server.`);
  }
}

async function main(argv: string[]): Promise<number> {
  const separator = argv.indexOf("--");
  const forwarded = separator < 0 ? [] : argv.slice(separator + 1);
  const { values, positionals } = parseArgs({
    args: separator < 0 ? argv : argv.slice(0, separator),
    options: {
      config: { type: "string" },
      via: { type: "string" },
      profile: { type: "string" },
      "api-url": { type: "string" },
      model: { type: "string" },
      "split-host": { type: "boolean" },
      help: { type: "boolean", short: "h" },
    },
    allowPositionals: true,
  });
  if (values.help || !argv.length) {
    console.log(usage);
    return 0;
  }
  const [command, action, verb] = positionals;
  const { config, profile, model, "api-url": apiUrl, "split-host": splitHost = false } = values;
  const via = values.via ?? (command === "models" || profile || apiUrl ? "api" : "proxy");
  if (Object.values(values).includes("")) throw new UsageError("Options require non-empty values.");
  if (via !== "api" && via !== "proxy") throw new UsageError("Expected --via api or --via proxy.");
  if (apiUrl && (config || profile)) throw new UsageError("--api-url already selects a mount. Omit --config and --profile.");
  if (via === "proxy" && (apiUrl || profile || model || command === "models")) {
    throw new UsageError("Use --via api for profile, URL and model selection. Pass native proxy arguments after --.");
  }
  if (splitHost && (command !== "codex" || action || via !== "proxy")) {
    throw new UsageError("--split-host applies to one Codex proxy session. For a daemon set openai_base_url in Codex config.toml.");
  }
  const options: Options = { via, config, profile, model, apiUrl, splitHost };
  if (command === "doctor" || command === "models") {
    if (action || separator >= 0 || model) throw new UsageError(usage);
    if (command === "doctor") return doctor(options);
    for (const item of await discoverModels(apiTarget(options))) console.log(item.id);
    return 0;
  }
  if (command !== "codex" && command !== "opencode") throw new UsageError(usage);
  const serve = command === "opencode" && action === "serve";
  if (action && !serve) {
    const status = action === "status" && positionals.length === 2;
    if (!status && (action !== (command === "codex" ? "daemon" : "service") || positionals.length !== 3)) {
      throw new UsageError(usage);
    }
    if (separator >= 0 || via !== "proxy") throw new UsageError("Shared lifecycle commands support proxy mode only.");
    const method = status ? "status" : verb;
    if ((method === "status" || method === "stop") && (config || values.via)) {
      throw new UsageError("Status and stop target the native agent. Omit gateway options.");
    }
    return command === "codex" ? daemon(method, config) : service(method, config);
  }
  if (verb) throw new UsageError(usage);
  checkForwarded(command, forwarded);
  const cmd = executable(command);
  const session = await prepare(command, options);
  return command === "codex" ? codex(cmd, session, forwarded) : opencode(cmd, session, forwarded, serve);
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = error instanceof UsageError ? 64 : 1;
}
