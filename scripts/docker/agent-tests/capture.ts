import { networkInterfaces } from "node:os";

if (Object.values(networkInterfaces()).flat().some((address) => address && !address.internal)) {
  throw new Error("Offline agent capture requires a loopback-only network namespace");
}

const endpoints = new Map([
  ["/v1/chat/completions", "chat_completions"],
  ["/v1/responses", "responses"],
  ["/v1/messages", "messages"],
]);

Bun.serve({
  hostname: "127.0.0.1",
  port: 4141,
  async fetch(request) {
    const { pathname } = new URL(request.url);
    if (pathname === "/ready") return new Response("ready");
    const endpoint = endpoints.get(pathname);
    if (request.method !== "POST" || !endpoint) return new Response(null, { status: 404 });
    const body: unknown = await request.json();
    const headers = ["x-openai-internal-codex-responses-lite", "anthropic-beta"]
      .flatMap((name) => request.headers.has(name) ? [`${name}=${request.headers.get(name)}`] : []);
    console.log(JSON.stringify({ endpoint, headers, body }));
    // Deliberately stop at the first model request. No response can trigger an agent tool.
    return Response.json({ error: { message: "Offline agent request captured", type: "invalid_request_error" } }, { status: 400 });
  },
});
