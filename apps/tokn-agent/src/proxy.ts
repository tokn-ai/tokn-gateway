import { proxyListener } from "./gateway";
import { executable } from "./process";

const proxyKeys = new Set([
  "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS",
  "CODEX_CA_CERTIFICATE", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE", "GIT_SSL_CAINFO",
]);

export function proxyEnv(config?: string): Record<string, string> {
  // Reject incompatible listeners before starting an agent or restarting a daemon.
  proxyListener(config);
  const gateway = executable("tokn-gateway");
  const result = Bun.spawnSync(
    [gateway, ...(config ? ["--config", config] : []), "proxy", "env", "--shell", "sh"],
    { stdin: "ignore", stdout: "pipe", stderr: "pipe" },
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
