import { executable, launch, probe, UsageError } from "../process";
import { proxyEnv } from "../proxy";
import type { Session } from "../session";

// OpenCode builds that predate the shared service already run in the foreground.
function capabilities(command: string) {
  const help = probe(command, "--help");
  return {
    standalone: /\s--standalone\b/.test(help),
    service: /\bopencode service\b/.test(help),
  };
}

export async function service(action: string, config?: string): Promise<number> {
  const cmd = executable("opencode");
  if (!["status", "start", "restart", "stop"].includes(action)) {
    throw new UsageError("Expected service start, restart, status or stop.");
  }
  if (!capabilities(cmd).service) {
    if (action !== "status") {
      throw new UsageError("This OpenCode build has no service command. Use tokn-agent opencode serve for a foreground server.");
    }
    console.log(`OpenCode ${probe(cmd, "--version")} runs in the foreground. No shared service command.`);
    return 0;
  }
  // Persisting service settings can stop the running service. Only pass child environment here.
  const settings = action === "start" || action === "restart" ? proxyEnv(config) : {};
  return launch(cmd, ["service", action], settings);
}

function inlineSettings(): Record<string, unknown> {
  const raw = process.env.OPENCODE_CONFIG_CONTENT;
  if (!raw) return {};
  try {
    const value = JSON.parse(raw);
    if (value && typeof value === "object" && !Array.isArray(value)) return value;
  } catch {
    // Existing user settings can include credentials. Never echo them in diagnostics.
  }
  throw new Error("OPENCODE_CONFIG_CONTENT must contain a JSON object to combine it with Tokn settings.");
}

function apiEnv(session: Extract<Session, { via: "api" }>): Record<string, string> {
  const config = inlineSettings();
  const useChat = session.api.endpoints.includes("chat_completions");
  const model = "tokn/" + session.model;
  const providers = config.provider;
  const inline = {
    ...config,
    model,
    small_model: model,
    enabled_providers: ["tokn"],
    provider: {
      ...(providers && typeof providers === "object" ? providers : {}),
      tokn: {
        name: "Tokn",
        npm: useChat ? "@ai-sdk/openai-compatible" : "@ai-sdk/openai",
        options: { baseURL: session.api.baseUrl, apiKey: "{env:TOKN_API_KEY}" },
        models: Object.fromEntries(session.models.map(({ id, name }) => [id, { name, tool_call: true }])),
      },
    },
  };
  // Leave room for the variable name under Linux's usual 128 KiB limit
  // for a single environment entry. A large picker should not prevent launch.
  const limit = 120 * 1024;
  let content = JSON.stringify(inline);
  if (Buffer.byteLength(content) > limit) {
    const tokn = inline.provider.tokn;
    tokn.models = { [session.model]: tokn.models[session.model] };
    content = JSON.stringify(inline);
    if (Buffer.byteLength(content) > limit) throw new Error("OpenCode inline settings are too large for the environment.");
    console.error("Model list too large for the environment. Only the selected model will appear in OpenCode.");
  }
  return { OPENCODE_CONFIG_CONTENT: content, TOKN_API_KEY: session.api.key ?? "tokn-local" };
}

export function opencode(cmd: string, session: Session, forwarded: string[], serve: boolean): Promise<number> {
  const args: string[] = [];
  if (serve) {
    args.push("serve");
  } else {
    const features = capabilities(cmd);
    if (features.standalone) args.push("--standalone");
    else if (features.service) throw new Error("This OpenCode build has a shared service but no --standalone option.");
  }
  return launch(cmd, [...args, ...forwarded], session.via === "api" ? apiEnv(session) : session.env);
}
