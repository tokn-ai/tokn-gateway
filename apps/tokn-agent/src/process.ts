import { writeFileSync } from "node:fs";

export class UsageError extends Error {}

export type Agent = "codex" | "opencode";

export function executable(name: Agent | "tokn-gateway"): string {
  const variable = { codex: "TOKN_CODEX_CMD", opencode: "TOKN_OPENCODE_CMD", "tokn-gateway": "TOKN_GATEWAY_BIN" }[name];
  const command = process.env[variable] || name;
  const path = Bun.which(command);
  if (!path) throw new Error(`Cannot find ${name}. Install it on PATH or set ${variable}.`);
  return path;
}

// Both versions and command help are local probes. Some agent builds write help to stderr.
export function probe(command: string, ...args: string[]): string {
  const result = Bun.spawnSync([command, ...args], { timeout: 10_000, stdin: "ignore" });
  if (!result.success) throw new Error(`Could not read ${args.join(" ")} from ${command}.`);
  return (result.stdout.toString() + "\n" + result.stderr.toString()).trim();
}

export async function launch(
  command: string,
  args: string[],
  settings: Record<string, string> = {},
  inspectOutput?: (output: string) => void,
): Promise<number> {
  const env = { ...process.env, ...settings };
  const cmd = [command, ...args];
  // Keep the TTY, signals and exit status with the agent where execve is available.
  if (!inspectOutput && process.platform !== "win32" && process.execve) {
    process.execve(command, cmd, env);
  }
  const child = Bun.spawn(cmd, {
    env, stdin: "inherit", stdout: inspectOutput ? "pipe" : "inherit", stderr: "inherit",
  });
  // Older Bun builds have no execve. A signal sent to the launcher alone
  // must also reach its agent, especially a long-lived foreground server.
  const handlers = (["SIGHUP", "SIGINT", "SIGTERM"] as const).map(signal => {
    const forward = () => child.kill(signal);
    process.on(signal, forward);
    return () => process.off(signal, forward);
  });
  try {
    const output = child.stdout ? await Bun.readableStreamToBytes(child.stdout) : undefined;
    const code = await child.exited;
    if (output) {
      writeFileSync(1, output);
      if (code === 0) inspectOutput?.(new TextDecoder().decode(output));
    }
    return code;
  } finally {
    for (const remove of handlers) remove();
  }
}
