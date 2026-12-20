import type { Session } from "../session";
import { executable, launch, UsageError } from "../process";
import { proxyEnv } from "../proxy";

function warnIfRunning(output: string): void {
  try {
    if (JSON.parse(output)?.status === "alreadyRunning") {
      console.error("Codex is already running. Its proxy is unchanged. Use daemon restart only after active work finishes.");
    }
  } catch {
    // A CLI version returning plain text still gets its original output and exit status.
  }
}

export function daemon(action: string, config?: string): Promise<number> {
  const cmd = executable("codex");
  if (action === "status" || action === "stop") {
    return launch(cmd, ["app-server", "daemon", action === "status" ? "version" : "stop"]);
  }
  if (action === "start" || action === "restart") {
    return launch(cmd, ["app-server", "daemon", action], proxyEnv(config), action === "start" ? warnIfRunning : undefined);
  }
  throw new UsageError("Expected daemon start, restart, status or stop.");
}

export function codex(cmd: string, session: Session, forwarded: string[]): Promise<number> {
  const args = ["--no-daemon"];
  if (session.via === "proxy") {
    if (session.splitHost) {
      if (!session.env.CODEX_CA_CERTIFICATE) throw new Error("--split-host requires a TLS interception rule. See codex-split-host.toml.");
      args.push("-c", 'model_provider="openai"', "-c", 'openai_base_url="https://codex.tokn.invalid"');
    }
    return launch(cmd, [...args, ...forwarded], session.env);
  }

  // Keep both the provider and model overrides local to this invocation.
  const provider = '{name="Tokn", wire_api="responses", env_key="TOKN_API_KEY", base_url='
    + JSON.stringify(session.api.baseUrl) + '}';
  args.push("-c", 'model_provider="tokn"', "-c", `model_providers.tokn=${provider}`, "-c", `model=${JSON.stringify(session.model)}`);
  return launch(cmd, [...args, ...forwarded], { TOKN_API_KEY: session.api.key ?? "tokn-local" });
}
