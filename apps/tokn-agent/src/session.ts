import { apiTarget, discoverModels, validModelText, type ApiTarget, type GatewayOptions, type Model } from "./gateway";
import { proxyEnv } from "./proxy";
import { UsageError, type Agent } from "./process";

export type Session =
  | { via: "proxy"; env: Record<string, string>; splitHost: boolean }
  | { via: "api"; api: ApiTarget; model: string; models: Model[] };

export interface Options extends GatewayOptions {
  via: "proxy" | "api";
  model?: string;
  splitHost: boolean;
}

export async function prepare(agent: Agent, options: Options): Promise<Session> {
  if (options.via === "proxy") {
    return { via: "proxy", env: proxyEnv(options.config), splitHost: options.splitHost };
  }
  if (options.model && !validModelText(options.model)) throw new UsageError("Expected a literal model ID.");
  const api = apiTarget(options);
  if (!api.endpoints.includes("responses") && (agent === "codex" || !api.endpoints.includes("chat_completions"))) {
    const required = agent === "codex" ? "Responses" : "Chat Completions or Responses";
    throw new Error(`Choose a profile with ${required} enabled for ${agent}.`);
  }
  const models = await discoverModels(api);
  const model = options.model ?? models[0]?.id;
  if (!model) throw new Error("The gateway listed no models. Check the profile and account access or specify --model.");
  if (!models.some(item => item.id === model)) models.push({ id: model, name: model });
  return { via: "api", api, model, models };
}
