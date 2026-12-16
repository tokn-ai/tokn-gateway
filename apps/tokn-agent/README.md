# tokn-agent

Launch Codex or OpenCode from a project directory with a running Tokn gateway.
Proxy mode keeps the agent's provider and login. API mode selects a gateway
profile and discovers its models when the process starts.

The launcher does not import credentials, sync model files, or write permanent
agent bindings. The agents still manage their normal state. For example,
[OpenCode can add a missing `$schema` field](https://github.com/anomalyco/opencode/blob/v1.19.6/packages/opencode/src/config/config.ts#L227-L230)
to its own config.

## Build and run

From the repository root with Bun installed, build the standalone executable and
add it to this shell's PATH.

```sh
bun install --frozen-lockfile
bun run build:agent
export PATH="$PWD/apps/tokn-agent/dist:$PATH"
tokn-agent --help
```

Alternatively run `bun --no-env-file /path/to/apps/tokn-agent/src/cli.ts`.
The CLI looks for `tokn-gateway`, `codex` and `opencode` on PATH. Set
`TOKN_GATEWAY_BIN`, `TOKN_CODEX_CMD` or `TOKN_OPENCODE_CMD` to override an
executable. Only the agent being launched needs to be installed. Use the
gateway CLI and v2 configuration that match the running service.
`--config PATH` selects the gateway file. Arguments after `--` go to the
agent in the current directory.

## API mode

```sh
tokn-agent doctor --via api
tokn-agent models --profile work
tokn-agent codex --via api --profile work --model gpt-5
tokn-agent opencode --profile work -- run "Explain this project"
tokn-agent opencode serve --profile work -- --hostname 127.0.0.1 --port 4096
```

- For `local_keys`, export a local gateway key as `TOKN_API_KEY` before
  launching. The key travels in the process environment. Use a trusted agent
  and project. Upstream credentials stay with the gateway.
- `--via api` uses the default profile. `--profile NAME` implies API mode.
  The launcher reads `tokn-gateway config list` and expects one `llm_api`
  listener. A custom profile binding path takes precedence over `/v1` or
  `/NAME/v1`. Choose a profile using gateway accounts.
- To connect without a local gateway CLI, use a full, trusted mount such as
  `tokn-agent codex --api-url https://gateway.example.org/work/v1`.
  This sends `TOKN_API_KEY` if present. Use HTTPS outside loopback.
  A URL alone assumes Responses for Codex and Chat Completions for OpenCode.
- Discovery calls `GET <mount>/models`. The first returned ID is the default.
  Use `--model ID` to select a specific model, including a qualified ID or a
  known model when discovery returns an empty list. The gateway enforces
  eligibility on each request.
- Codex needs Responses and gets per-process `-c` overrides. OpenCode prefers
  Chat Completions and uses Responses for a Responses-only profile. It gets
  an inline `tokn` provider with the selected main and small model. Existing
  `OPENCODE_CONFIG_CONTENT` must be a JSON object. Unrelated settings are
  preserved. Only the Tokn provider is enabled for this launch. If the
  model list would make the inline settings exceed 120 KiB, the launcher
  warns and includes only the selected model.

## Proxy mode

```sh
tokn-agent doctor
tokn-agent codex
tokn-agent codex --config ./gateway.toml -- --model gpt-5
tokn-agent opencode --via proxy -- run "Explain this project"
```

Proxy mode is the default. Configure one [forward proxy](../../README.md#proxy-mode).
Use it only where the allowed local clients are trusted. The launcher
cannot send a Bearer header on proxy CONNECT. Proxy doctor checks the
configured listener without generating certificates or testing connectivity.
API doctor also queries the selected model list.

The launcher reads proxy and CA settings from `tokn-gateway proxy env`
for the child process. Tokn can generate its interception CA during this step.
A tunnel preserves the agent's original TLS connection. To route a request
through a Tokn account, the gateway needs a matching interception rule
and binding.

## Shared processes

Ordinary sessions use `codex --no-daemon` and OpenCode's `--standalone` when
supported. They leave any shared process running. Explicit service commands
use the native agent's configuration directory. Status and stop work without
the gateway. Start and restart use proxy mode and can take `--config PATH`.

```sh
tokn-agent codex status
tokn-agent codex daemon start
tokn-agent codex daemon restart
tokn-agent codex daemon stop

tokn-agent opencode status
tokn-agent opencode service start
tokn-agent opencode service restart
tokn-agent opencode service stop
```

Codex [keeps the environment it starts with](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/app-server-daemon/README.md#L19-L21).
Status calls `codex app-server daemon version` and can exit nonzero when
stopped. Start warns on `alreadyRunning`. **Restart affects every attached
client.** Let active work finish before restarting to change the proxy.
Then launch ordinary `codex` clients with the same `CODEX_HOME`.

OpenCode service commands require an executable advertising `opencode service`.
The launcher passes proxy settings to the native command. They apply to a
[service started from this environment](https://opencode.ai/docs/network/).
It leaves persistent service settings alone. With OpenCode 1.18.10 and 1.19.6, use
`tokn-agent opencode serve` for a foreground server in either mode.

## Route models and keep Remote Control connected

A tunnel preserves WebSockets but hides model requests from Tokn. Intercepting
all of `chatgpt.com` also intercepts the [Remote Control WebSocket](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/app-server-transport/src/transport/remote_control/protocol.rs#L288-L295).
Tokn rejects intercepted upgrades with HTTP 426 before checking HTTP paths.

For a ChatGPT login with the built-in OpenAI provider, use a separate model
host. The [example listener](examples/codex-split-host.toml) intercepts only
`codex.tokn.invalid:443`. The proxy handles that name locally, so no DNS or
hosts file changes are needed. Connections to `chatgpt.com` stay encrypted.

**Use this example only on a trusted single-user machine.** Its loopback
listener uses `client_auth = "none"`. Any local process can use the proxy
and spend gateway account quota. The launcher cannot supply the Bearer header
required by a `local_keys` proxy. Tokn can read model requests sent to the
intercepted host. Review request retention and protect the CA private key.

1. Review `examples/codex-split-host.toml` and add the fragment to a v2 gateway configuration
   with a managed `default` profile. Replace any existing forward proxy example.
   Keep the current API listener and outbound proxy settings. Check that
   `service.outbound.no_proxy` has no entry matching `codex.tokn.invalid` or `*`.
   Restart the gateway after changing its listeners.
2. Try one session with `tokn-agent codex --split-host`.
   This selects the built-in OpenAI provider and sets the model URL for this session.
3. To use it with the shared daemon, set the [model URL](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/core/config.schema.json#L9474-L9477) in
   `$CODEX_HOME/config.toml` (normally `~/.codex/config.toml`) before any tables.
   Use the built-in `openai` model provider. Start or explicitly restart the
   daemon through the tool. Passing a config override to `daemon start` does
   not set the model URL for future clients.

```toml
openai_base_url = "https://codex.tokn.invalid"
```

Check Tokn's request history for a successful routed `POST /responses`.
A 426 on the preceding WebSocket request is expected when Codex [falls back
to HTTP streaming](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/core/src/client.rs#L2428-L2442).
The example relays model discovery and compaction with the client's own
credentials to the configured `codex` provider. Check that provider's base URL
before using the example.

The model hostname depends on this proxy. To revert, restore the previous
Codex setting and restart the idle daemon from a shell with the original
environment using `codex app-server daemon restart` before removing the listener.

## Verification

Run `bun --cwd apps/tokn-agent check` and `bun --cwd apps/tokn-agent test`
from the repository root to check just the launcher. The CLI tests use
temporary agent stubs and loopback HTTP servers. Real-agent smoke checks on
Linux covered Codex 0.177.3 and OpenCode 1.18.10 and 1.19.6.
