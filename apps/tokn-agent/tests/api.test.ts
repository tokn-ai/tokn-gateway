import { afterEach, beforeEach, expect, test } from "bun:test";
import { run } from "./fixture";

const requests: Array<{ path: string; auth: string | null }> = [];
let server: Bun.Server<undefined>;
let url: string;
let settings: string;
let reply: () => Response;

beforeEach(() => {
  requests.length = 0;
  reply = () => Response.json({
    data: [
      { id: "default-model" },
      { id: "provider/model", x_tokn_router: { name: "Full model name" } },
      { id: "default-model" },
    ],
  });
  server = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    fetch(request) {
      requests.push({ path: new URL(request.url).pathname, auth: request.headers.get("authorization") });
      return reply();
    },
  });
  url = `http://127.0.0.1:${server.port}`;
  settings = `schema_version = 2
[defaults]
[listeners.api]
kind = "llm_api"
bind = "0.0.0.0:${server.port}"
client_auth = "local_keys"
[profiles.work]
route = "managed"
binding = { path = "/custom/team/", endpoints = ["responses"] }
[profiles.chat]
route = "managed"
binding = { endpoints = ["chat_completions"] }
[profiles.relay]
route = "relay"
[profiles.external]
route = "external"
[routes.managed]
kind = "managed"
[routes.relay]
kind = "relay"
credentials = { kind = "client" }
[routes.external]
kind = "relay"
destination = { kind = "original" }
`;
});

afterEach(async () => { await server.stop(true); });

function api(args: string[], env: Record<string, string> = {}) {
  return run(args, { SETTINGS: settings, TOKN_API_KEY: "fixture-key", ...env });
}

test("models lists the authenticated default profile without invoking an agent", async () => {
  const result = await api(["models"]);
  expect(result.code, result.stderr).toBe(0);
  expect(requests).toEqual([{ path: "/v1/models", auth: "Bearer fixture-key" }]);
  expect(result.stdout).toBe("default-model\nprovider/model\n");
  expect(result.calls).toEqual([]);
});

test("Codex uses the configured mount and a temporary Responses provider with an env key", async () => {
  const result = await api(["codex", "--via", "api", "--config", "team.toml", "--profile", "work",
    "--model", "provider/model", "--", "exec", "test prompt"]);
  expect(result.code, result.stderr).toBe(0);
  expect(result.gateway).toEqual(["--config", "team.toml", "config", "list"]);
  expect(requests).toEqual([{ path: "/custom/team/models", auth: "Bearer fixture-key" }]);
  const { args, usesKey } = result.calls[0];
  expect(args).toContain("--no-daemon");
  expect(args).toContain('model_provider="tokn"');
  expect(args).toContain('model="provider/model"');
  expect(args.join(" ")).toContain(`base_url="${url}/custom/team"`);
  expect(args.join(" ")).toContain('env_key="TOKN_API_KEY"');
  expect(args.slice(-2)).toEqual(["exec", "test prompt"]);
  expect(usesKey).toBe(true);
  expect(JSON.stringify(result)).not.toContain("fixture-key");
});

test("OpenCode discovers models at launch, selects Chat Completions, and keeps unrelated inline settings", async () => {
  const result = await api(["opencode", "--profile", "chat", "--", "run", "test prompt"], {
    OPENCODE_CONFIG_CONTENT: JSON.stringify({ snapshot: false, provider: { custom: { name: "Custom" } } }),
  });
  expect(result.code, result.stderr).toBe(0);
  expect(requests[0].path).toBe("/chat/v1/models");
  const { args, OPENCODE_CONFIG_CONTENT, usesKey } = result.calls[0];
  expect(args).toEqual(["run", "test prompt"]);
  expect(usesKey).toBe(true);
  expect(JSON.stringify(result)).not.toContain("fixture-key");
  const content = JSON.parse(OPENCODE_CONFIG_CONTENT);
  expect(content).toMatchObject({
    model: "tokn/default-model", enabled_providers: ["tokn"], snapshot: false,
    provider: {
      custom: { name: "Custom" },
      tokn: {
        npm: "@ai-sdk/openai-compatible",
        options: { baseURL: url + "/chat/v1", apiKey: "{env:TOKN_API_KEY}" },
        models: { "provider/model": { name: "Full model name" } },
      },
    },
  });
});

test("OpenCode selects Responses when the profile exposes only that endpoint", async () => {
  const result = await api(["opencode", "serve", "--profile", "work", "--model", "provider/model"]);
  expect(result.code, result.stderr).toBe(0);
  const config = JSON.parse(result.calls[0].OPENCODE_CONFIG_CONTENT);
  expect(config.provider.tokn.npm).toBe("@ai-sdk/openai");
  expect(config.model).toBe("tokn/provider/model");
  expect(result.calls[0].args).toEqual(["serve"]);
});

test("model metadata cannot add OpenCode substitutions or terminal control codes", async () => {
  reply = () => Response.json({ data: [
    { id: "safe", name: "{env:TOKN_API_KEY}" },
    { id: "{file:config}" },
    { id: "two\nlines" },
    { id: "\u001b[0m" },
  ] });
  const listed = await api(["models"]);
  expect(listed.stdout).toBe("safe\n");
  const result = await api(["opencode", "--via", "api"]);
  const models = JSON.parse(result.calls[0].OPENCODE_CONFIG_CONTENT).provider.tokn.models;
  expect(models).toEqual({ safe: { name: "safe", tool_call: true } });
  const unsafe = await api(["opencode", "--profile", "chat", "--model", "{env:TOKN_API_KEY}"]);
  expect(unsafe.code).toBe(64);
  expect(unsafe.calls).toEqual([]);
});

test("OpenCode still launches when a large model list would overflow its environment", async () => {
  reply = () => Response.json({ data: Array.from({ length: 3200 }, (_, i) => ({ id: `test-model-${i}` })) });
  const result = await api(["opencode", "--via", "api", "--model", "test-model-3199"]);
  expect(result.code, result.stderr).toBe(0);
  expect(result.stderr).toContain("Only the selected model");
  const config = JSON.parse(result.calls[0].OPENCODE_CONFIG_CONTENT);
  expect(config.model).toBe("tokn/test-model-3199");
  expect(Object.keys(config.provider.tokn.models)).toEqual(["test-model-3199"]);
});

test("an explicit API mount can be used without a gateway executable", async () => {
  const result = await api(["doctor", "--api-url", url + "/custom/v1/"], { TOKN_GATEWAY_BIN: "unavailable" });
  expect(result.code, result.stderr).toBe(0);
  expect(requests[0].path).toBe("/custom/v1/models");
  expect(result.stdout).toContain("2 models");
  expect(result.gateway).toBeNull();
  expect(result.calls).toEqual([]);
});

test("invalid API URLs never receive a request or appear in diagnostics", async () => {
  for (const mount of [
    url + "/v1?key=secret", url + "/v1#secret", url.replace("://", "://user:secret@"),
    "file:///tmp/secret", "http:secret",
  ]) {
    const result = await api(["models", "--api-url", mount]);
    expect(result.code).toBe(64);
    expect(result.stderr).not.toContain("secret");
  }
  expect(requests).toEqual([]);
});

test("a missing agent fails before model discovery or certificate generation", async () => {
  for (const via of ["api", "proxy"]) {
    const result = await api(["opencode", "--via", via], { TOKN_OPENCODE_CMD: "missing" });
    expect(result.stderr).toContain("TOKN_OPENCODE_CMD");
    expect(result.gateway).toBeNull();
  }
  expect(requests).toEqual([]);
});

test("an unauthenticated listener does not receive an inherited gateway key", async () => {
  const result = await api(["codex", "--via", "api"], { SETTINGS: settings.replace("local_keys", "none") });
  expect(result.code, result.stderr).toBe(0);
  expect(requests[0].auth).toBeNull();
  expect(result.calls[0].usesKey).toBe(false);
});

test("empty discovery requires an explicit model", async () => {
  reply = () => Response.json({ data: [] });
  const missing = await api(["opencode", "--via", "api"]);
  expect(missing.code).not.toBe(0);
  expect(missing.calls).toEqual([]);
  const known = await api(["opencode", "--via", "api", "--model", "known"]);
  expect(known.code, known.stderr).toBe(0);
  expect(JSON.parse(known.calls[0].OPENCODE_CONFIG_CONTENT).model).toBe("tokn/known");
});

test("a protected listener fails before discovery if the key is missing", async () => {
  const result = await api(["opencode", "--via", "api"], { TOKN_API_KEY: "" });
  expect(result.code).not.toBe(0);
  expect(result.stderr).toContain("TOKN_API_KEY");
  expect(requests).toEqual([]);
  expect(result.calls).toEqual([]);
});

for (const profile of ["unknown", "relay", "external", "chat"]) {
  test(`rejects the incompatible Codex profile ${profile} before discovery`, async () => {
    const result = await api(["codex", "--profile", profile]);
    expect(result.code).not.toBe(0);
    expect(requests).toEqual([]);
    expect(result.calls).toEqual([]);
  });
}

for (const code of [200, 302, 401, 500]) {
  test(`does not follow redirects, launch an agent, or expose invalid discovery content (HTTP ${code})`, async () => {
    reply = () => new Response("sensitive upstream details", { status: code, headers: { location: url + "/other" } });
    const result = await api(["opencode", "--via", "api"]);
    expect(result.code).not.toBe(0);
    expect(requests).toHaveLength(1);
    expect(result.calls).toEqual([]);
    expect(result.stderr).not.toContain("fixture-key");
    expect(result.stderr).not.toContain("sensitive");
  });
}
