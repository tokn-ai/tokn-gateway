# Codex proxy tools

Use Bun to launch one interactive Codex session or manage the local shared
daemon. The [daemon keeps the proxy environment it starts with](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/app-server-daemon/README.md#L19-L21).
A new terminal can attach to an existing daemon with different settings.

## One session

Start Tokn with exactly one [forward proxy](../../README.md#proxy-mode).
Run the tool from your project directory. The examples assume the repo root.

```sh
bun scripts/codex-proxy/cli.ts session
bun scripts/codex-proxy/cli.ts --config ./gateway.toml session -- --model gpt-5
```

The tool gets proxy and CA settings from `tokn-gateway proxy env` and launches
`codex --no-daemon`. An existing daemon keeps running. Pass Codex arguments
after `--`. Run the file by absolute path to work in another project.

The tool uses `tokn-gateway` and `codex` on PATH. Set `TOKN_GATEWAY_BIN` or
`TOKN_CODEX_CMD` to an executable path to override either one. Use the same
gateway version and configuration as the running service. The launcher
leaves both configuration files alone. Tokn can generate its interception CA
when resolving the proxy environment.

## Shared daemon

Use the same `CODEX_HOME` as the clients you want to manage. The `--config`
option selects only the gateway configuration for start and restart.
Check the daemon first. Status calls `codex app-server daemon version`, which
can exit nonzero if the daemon is stopped. Status and stop work even when the
gateway is unavailable.

```sh
bun --cwd scripts codex-proxy daemon status
bun --cwd scripts codex-proxy daemon start
```

Start keeps an existing daemon and prints a warning if Codex reports
`alreadyRunning`. To apply new proxy settings, let active work finish and
explicitly restart the daemon. This affects every attached client.

```sh
bun --cwd scripts codex-proxy daemon restart
```

Then launch ordinary `codex` clients. Use `bun --cwd scripts codex-proxy daemon stop`
to stop the daemon. The package shortcut runs in `scripts/`, so use absolute
paths for a custom gateway configuration.

## Route models and keep Remote Control connected

A tunnel preserves WebSockets but hides model requests from Tokn. Intercepting
all of `chatgpt.com` also intercepts the [Remote Control WebSocket](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/app-server-transport/src/transport/remote_control/protocol.rs#L288-L295).
Tokn rejects intercepted upgrades with HTTP 426 before checking HTTP paths.

For a ChatGPT login with the built-in OpenAI provider, use a separate model
host. The [example listener](split-host.toml) intercepts only
`codex.tokn.invalid:443`. The proxy handles that name locally, so no DNS or
hosts file changes are needed. Connections to `chatgpt.com` stay encrypted.

**Use this example only on a trusted single-user machine.** Its loopback
listener uses `client_auth = "none"`. Any local process can use the proxy
and spend gateway account quota. The launcher cannot supply the Bearer header
required by a `local_keys` proxy. Tokn can read model requests sent to the
intercepted host. Review request retention and protect the CA private key.

1. Review `split-host.toml` and add the fragment to a v2 gateway configuration
   with a managed `default` profile. Replace any existing forward proxy example.
   Keep the current API listener and outbound proxy settings. Check that
   `service.outbound.no_proxy` has no entry matching `codex.tokn.invalid` or `*`.
   Restart the gateway after changing its listeners.
2. Try one session with `bun scripts/codex-proxy/cli.ts session --split-host`.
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

Tested with Codex 0.177.3 on Linux. Run `bun --cwd scripts check` and
`bun --cwd scripts test` for the credential-free CLI tests.
