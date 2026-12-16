import { executable, UsageError } from "./process";

export interface GatewayOptions {
  config?: string;
  profile?: string;
  apiUrl?: string;
}

// Only consume fields needed for client connections. Tokn validates the full v2 file.
interface Listener {
  kind: string;
  bind: string;
  client_auth: string;
}
interface Profile {
  route?: string;
  binding?: { path?: string; endpoints?: string[] };
}
interface GatewayConfig {
  schema_version: number;
  listeners: Record<string, Listener>;
  defaults?: Profile;
  profiles: Record<string, Profile>;
  routes: Record<string, { destination?: { kind: string }; credentials?: { kind: string } }>;
}

export interface ApiTarget {
  baseUrl: string;
  key?: string;
  endpoints: string[];
}

export interface Model {
  id: string;
  name: string;
}

function gatewayConfig(config?: string): GatewayConfig {
  const result = Bun.spawnSync([
    executable("tokn-gateway"), ...(config ? ["--config", config] : []), "config", "list",
  ], { stdin: "ignore", stderr: "pipe" });
  if (!result.success) throw new Error("Could not read Tokn v2 settings. Check --config and the gateway version.");
  let settings: GatewayConfig;
  try {
    settings = Bun.TOML.parse(result.stdout.toString()) as GatewayConfig;
  } catch {
    throw new Error("Invalid TOML returned by tokn-gateway config list.");
  }
  if (settings.schema_version !== 2 || !settings.listeners) throw new Error("Expected a v2 gateway configuration.");
  return settings;
}

function listener(settings: GatewayConfig, kind: "llm_api" | "forward_proxy"): Listener {
  const matches = Object.values(settings.listeners).filter(entry => entry.kind === kind);
  if (matches.length !== 1) {
    const hint = kind === "llm_api" ? " Or specify the API mount directly with --api-url." : "";
    throw new Error(`Expected exactly one ${kind} listener, found ${matches.length}.${hint}`);
  }
  return matches[0];
}

export function proxyListener(config?: string): Listener {
  const proxy = listener(gatewayConfig(config), "forward_proxy");
  if (proxy.client_auth !== "none") {
    throw new Error("The launcher cannot supply a Bearer header on proxy CONNECT. Use an API profile instead.");
  }
  return proxy;
}

function apiBaseUrl(raw: string): string {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw new UsageError("Expected a full API URL, for example http://127.0.0.1:4141/v1.");
  }
  if (!/^https?:\/\//i.test(raw) || url.username || url.password || /[?#]/.test(url.href)) {
    throw new UsageError("Use an HTTP(S) API mount without credentials, query or fragment.");
  }
  return url.href.replace(/\/+$/, "");
}

const defaultEndpoints = ["responses", "chat_completions", "messages"];

export function apiTarget({ config, profile = "default", apiUrl }: GatewayOptions): ApiTarget {
  const key = process.env.TOKN_API_KEY || undefined;
  if (apiUrl) return { baseUrl: apiBaseUrl(apiUrl), key, endpoints: ["responses", "chat_completions"] };

  const settings = gatewayConfig(config);
  const api = listener(settings, "llm_api");
  const entry = profile === "default" && settings.defaults
    ? settings.defaults
    : Object.hasOwn(settings.profiles ?? {}, profile) ? settings.profiles[profile] : undefined;
  if (!entry) throw new Error(`Unknown gateway profile "${profile}".`);
  const route = entry.route && settings.routes?.[entry.route];
  if (route && route.destination?.kind === "original") throw new Error(`Profile "${profile}" is proxy-only.`);
  if (route && route.credentials?.kind === "client") {
    throw new Error("Choose a profile that uses gateway accounts. This relay requires the client's upstream credentials.");
  }
  if (api.client_auth === "local_keys" && !key) {
    throw new Error("This listener requires a local gateway key. Set TOKN_API_KEY.");
  }
  const mount = entry.binding?.path ?? (profile === "default" ? "/v1" : `/${profile}/v1`);
  // A wildcard bind describes the server. Use loopback to reach it from this host.
  const address = api.bind.replace(/^0\.0\.0\.0:/, "127.0.0.1:").replace(/^\[::\]:/, "[::1]:");
  return {
    baseUrl: apiBaseUrl(`http://${address}${mount}`),
    key: api.client_auth === "local_keys" ? key : undefined,
    endpoints: entry.binding?.endpoints ?? defaultEndpoints,
  };
}

// Model metadata goes to terminals and into OpenCode's interpolated JSON.
// Provider data must remain literal there.
export function validModelText(value: unknown): value is string {
  return typeof value === "string" && !!value.trim() && !/[\x00-\x1f\x7f-\x9f]|\{(?:env|file):/i.test(value);
}

export async function discoverModels(target: ApiTarget): Promise<Model[]> {
  const url = target.baseUrl + "/models";
  let response: Response;
  try {
    response = await fetch(url, {
      headers: target.key ? { Authorization: `Bearer ${target.key}` } : {},
      redirect: "error",
      signal: AbortSignal.timeout(35_000),
    });
  } catch {
    throw new Error(`Could not reach ${url}. Check the gateway address and that it is running.`);
  }
  if (!response.ok) {
    const hint = [401, 403].includes(response.status) ? " Check TOKN_API_KEY and its permissions." : "";
    throw new Error(`Model discovery failed at ${url} (HTTP ${response.status}).${hint}`);
  }
  const json = await response.json().catch(() => null) as { data?: unknown } | null;
  if (!Array.isArray(json?.data)) throw new Error(`Expected a model list from ${url}.`);
  const models = new Map<string, Model>();
  for (const item of json.data) {
    const id = item?.id;
    if (!validModelText(id) || models.has(id)) continue;
    const name = item.x_tokn_router?.name ?? item.name;
    models.set(id, { id, name: validModelText(name) ? name : id });
  }
  return [...models.values()];
}
