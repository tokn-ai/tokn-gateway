# Tokn Gateway

Local, account-aware LLM gateway for OpenAI-compatible clients.

Tokn Gateway runs a local HTTP API and optional MITM forward proxy, routes requests
across configured provider accounts, and records local usage/session/request
history. GitHub Copilot is still the default provider, but the gateway now also
supports OpenAI, ChatGPT Codex, OpenCode Go, DeepSeek, llama.cpp, Z.ai, and
Zhipu BigModel.

The shipped Cargo package is `tokn-gateway-cli` and the binary is
`tokn-gateway`.

## Active Development

**This project is moving quickly.** Config shape, database schemas, API
behavior, provider routing, and proxy behavior are all expected to change as the
gateway settles.

## Features

- OpenAI-compatible local API on `127.0.0.1:4141`.
- Endpoints for `GET /v1/models`, `POST /v1/chat/completions`,
  `POST /v1/responses`, and `POST /v1/messages`.
- Profile-prefixed routes like `/{profile}/v1/chat/completions`.
- Client API keys with per-key provider allowlists.
- Multiple accounts per provider with active/fallback/disabled tiers.
- [Local control page](#local-control-page) with the desktop app’s request history, routing and account controls.
- Managed routing by model capability, provider-qualified ID, or family.
- Relay routes for preserving upstream payloads.
- Streaming support through the shared request pipeline.
- Local SQLite-backed usage, session, and request-body persistence.
- Optional HTTP CONNECT proxy with local CA generation for agent workflows.

See [Docker setup and shutdown](docs/docker.md) for an authenticated configuration.
Docker agent-test helpers live under [`scripts/`](scripts/README.md).
They load the CI image artifact, run a persistent gateway container, and launch
disposable Codex, Claude Code, OpenCode, Pi, and DSH agent containers through Bun.

## Install

From this workspace:

```sh
cargo install --path apps/gateway-cli
```

Or run directly during development:

```sh
cargo run -p tokn-gateway-cli -- --help
```

## Quick Start

Start with a v2 configuration, add an account, and point your client at
the local API. Skip initialization if you already have a v2 file.

```sh
# Create config.toml without adding credentials.
tokn-gateway config init --yes

# Import an OpenAI API key for the default managed route.
OPENAI_API_KEY=sk-... tokn-gateway account import --provider openai --from env --id openai

# Start the local API server.
tokn-gateway serve

# Send a chat-completions request.
curl http://127.0.0.1:4141/v1/chat/completions \
  -H 'content-type: application/json' \
  -d '{
    "model": "gpt-4o",
    "messages": [{"role": "user", "content": "hi"}],
    "stream": true
  }'
```

For clients that expect `OPENAI_BASE_URL`, use:

```sh
export OPENAI_BASE_URL=http://127.0.0.1:4141/v1
```

## Local control page

Open [http://127.0.0.1:4141/](http://127.0.0.1:4141/) on the gateway host
after starting `tokn-gateway serve`. The gateway serves the
[desktop app](apps/desktop/README.md) interface at the root of each local
`llm_api` listener. Use the listener’s configured port if you changed the
default. No separate UI server or Tauri installation is required.

- **Live** opens first. Select a recorded request to see its conversation,
  tools, payloads and metadata in **Investigate**. **Trends** shows usage
  over time. In-flight worker details require the Unix frontend.
- **Routing** and **Configuration** share a draft. Validate and save changes
  together. The gateway watches the files and reports when a restart is needed.
- **Accounts** groups accounts by provider. Open an account’s settings and
  choose **Active**, **Fallback**, **Disabled** or **Use only**. The last option
  makes that account active and moves its provider’s other active accounts to
  fallback, even if a filter hides them. Disabled peers and other providers
  keep their settings. Choose **Save changes** to apply across profiles.
- Select the gateway status in the toolbar for listeners, worker status,
  persistence and manual reload. Process start and stop, file imports and
  environment imports stay in the desktop app. The browser supports device
  sign-in and pasting credentials for providers that offer those methods.

The control page trusts local processes on the host. It can read recorded
requests and change gateway settings. Both ends of the connection must be
loopback addresses, including when the API listens on `0.0.0.0`. API keys and
model CORS rules do not grant remote control access. Keep this endpoint private
and avoid forwarding it through a reverse proxy or tunnel.

On Unix the frontend owns the page. To upgrade an existing installation,
restart the frontend with the updated binary once. See
[frontend lifecycle](docs/version-dispatch.md#start-and-upgrade).

## Client API Keys

Set `client_auth` on each listener. The loopback API created by `config init`
uses `"none"`. To require a client key, update the listener as shown below.
Create a key before restarting the gateway.

```toml
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "local_keys"
```

Create a key with access to every current and future provider (the default):

```sh
tokn-gateway api-key create my-client
```

Restrict a key by repeating `--provider`:

```sh
tokn-gateway api-key create openai-client \
  --provider openai \
  --provider github-copilot
```

The secret is printed only when the key is created. Send it as a standard
Bearer token (or as `x-api-key`):

```sh
curl http://127.0.0.1:4141/v1/models \
  -H "authorization: Bearer $TOKN_API_KEY"
```

With `local_keys`, every API mount on the listener requires a valid key.
The key's provider allowlist applies to model and provider discovery,
routing, retries, and session affinity. Provider permissions default to `*`.
An explicit `*` cannot be combined with individual provider IDs.

List or revoke keys with:

```sh
tokn-gateway api-key list
tokn-gateway api-key revoke KEY_ID
```

Enabling authentication with no active keys fails closed. Managed upstream
requests omit the gateway credential. On a `forward_proxy` listener configured
with `local_keys`, every proxy request, including CONNECT, requires exactly
one `Proxy-Authorization` header. Clients can send `Bearer <key>` or use
HTTP Basic with username `tokn` and the local key as the password. Both
schemes enforce the same provider permissions and revocation checks. The
username cannot select a route.

```sh
curl --proxy http://127.0.0.1:4142 \
  --proxy-header "Proxy-Authorization: Bearer $TOKN_API_KEY" \
  https://api.openai.com/v1/models
```

For a client that reads proxy URLs from a private environment file, use
`https_proxy=http://tokn:<key>@127.0.0.1:4142`. Protect the file and use a
dedicated key. The proxy header travels before the destination TLS handshake,
so use loopback or an encrypted network for the connection to the proxy.

For authenticated managed requests, persistence records the key name as the
request `user` and its non-secret key id as `ctx_json.api_key_id` in request and
usage data. The token and its hash are never copied into those databases.

## Config And Data

The gateway, Desktop, and standard SDKs require `schema_version = 2`.
The default directory is `~/.tokn/router/`.

- `config.toml` holds the entire gateway policy, including model scores.
- `agent.yaml` holds agent integration preferences for link and sync.
- `auth.yaml`: user-managed and shared account credentials.
- `auth.d/`: credential-only fragments owned by linked agents.
- `access.db`: hashed client API keys and provider permissions.
- `usage.db`: usage summaries.
- `sessions.db`: semantic message trees captured from live sessions.
- `requests/`: archived request bodies.
- `ca/`: proxy CA material.
- `logs/`: file logs when enabled.

Print the config path with:

```sh
tokn-gateway config path
```

### Upgrade an unversioned file

Existing v2 files need no conversion. An unversioned file is rejected on
startup, edits, and reload. A failed reload leaves the active generation
running. The gateway no longer reads `config.d` or inline account entries.

Before upgrading, back up your configuration and credentials. If you linked
agents with a previous gateway, use that build to unlink them first. Convert
the file with the previous gateway binary from [commit e8f1df76](https://github.com/tokn-ai/tokn-gateway/commit/e8f1df7696592e7a14e9f6d6417c1768612972bb).
Write the result to a **different file**.

```sh
cd ~/.tokn/router
/path/to/previous/tokn-gateway --config config.toml config migrate-v2 > config.v2.toml
```

For a legacy forward proxy, add `--with-proxy` to that conversion command.
Review its warnings, confirm that credentials are in `auth.yaml` or `auth.d`,
and check the candidate with `tokn-gateway --config config.v2.toml config list`.
Replace the primary file only after a successful conversion and review.
Start the gateway and re-link agents using the new build. The new CLI has
no `config migrate-v2` command.

See [gateway configuration](#gateway-configuration) for the minimal v2 file,
account selection, model scores, and listener examples.

## Database

When `service.persistence.enabled` is true, the gateway writes local SQLite state under
`~/.tokn/router/` unless paths are overridden:

- `usage.db` stores aggregate request usage for `tokn-gateway usage`.
- `sessions.db` stores semantic message trees for successful live requests with a session id.
- `requests/` stores day-rotated request databases named like
  `2026-06-09.db`.

The session writer hashes the input and response messages in order. It reuses
the longest matching prefix in the database, even across threads and sessions,
and writes only the new messages. Recording trusts stored hashes without
rereading or repairing the associated content. Root and subagent threads
remain grouped under their shared session.

Set `record_sessions = false` to disable live semantic capture without disabling request or usage persistence.

Each daily database records request and response metadata. With
`record_request_bodies = true`, it also captures bodies up to `body_max_bytes`
(10 MiB by default). Larger bodies are forwarded normally and their headers,
status, and errors are still recorded. Request size limits are disabled by default.

New daily databases store each distinct body once, keyed by SHA-256. A capture
keeps its recorded HTTP headers and points to the body. For gzip and Zstandard,
a successful decode stores the decoded bytes and sets a flag on that capture.
If decoding fails, the capture keeps the original bytes. Similar bodies can
share data through delta chains. The writer defaults to a maximum chain depth
of 16 and searches the four preceding requests in the same session. It keeps
recent reconstructed bodies in a cache capped at 128 MiB. An active schema-v8
day continues writing inline bodies, and an active schema-v9 day continues
searching one previous request with a maximum depth of 4. The new settings take
full effect with the next new day.

Configure capture and delta search under `[service.persistence]`.
`body_max_bytes` defaults to 10 MiB (`10485760` bytes).
`body_delta_depth` accepts values from 0 to 128. Setting it to 0 keeps exact
deduplication and disables deltas. `body_delta_window` accepts values from 1 to 32.

```toml
[service.persistence]
body_max_bytes = 10485760
body_delta_depth = 16
body_delta_window = 4
```

Native v2 configs can separately opt into request size limits with
`service.request_limits.max_wire_bytes`,
`service.request_limits.max_decoded_bytes`, or a forward-proxy listener's
`request_body_max_bytes`. These limits apply only when explicitly configured;
they do not inherit the body capture threshold.

Requests rejected before the pipeline starts are also saved as failed records,
including their request ID, status, error, timing, URL, and redacted headers.
Rejected request bodies are omitted.

Inspect the routing decision for each recorded attempt in **Investigate** on the
[local control page](#local-control-page) or in the desktop app. The CLI
command defaults to the 20 newest attempts for
the current UTC day. Use `--day YYYY-MM-DD` for an older live or archived day.

```sh
tokn-gateway requests routing --query gpt-6.2-sol --errors-only
tokn-gateway requests routing --day 2026-07-14 --limit 50 --format json
```

The recorded mode, profile and route come from the policy used at the time.
A selection identifies the configured provider even when it uses a shared
driver. A blocked attempt records the earliest eligible cooldown remaining
at resolution and, when known, the provider and HTTP response that started
it. Overlapping failures share the original cause. A transport failure can
change the next attempt without putting the account on cooldown. Older
records may have only a mode or no routing information.

With persistence enabled, the gateway starts a maintenance task that scans request
databases at startup and every six hours. On Unix the frontend keeps that task
running across worker replacements. A worker configured with a separate request
history directory maintains that directory.
By default, it compresses days at least 7 days old and prunes the original `.db`
files at 10 days, after verifying them against their archives. The default
writes one `<day>.pack.zst` file per supported request database using Zstandard
level 19. It writes a `<day>.db.zstd` snapshot for databases it cannot pack.
In a build with XZ support, set `archive_extension = "pack.xz"`
under `[service.persistence]` to use XZ. Tokn Pack holds the
SQLite metadata snapshot, original captured headers, body hashes and offsets,
and packed bodies. The outer compression layer compresses the whole pack, including
SQLite, in independently readable chunks of up to 64 MiB. Bodies use exact
deduplication and deltas across up to eight recent requests in the same session,
with chains limited to 64 deltas. The pack preserves exact decoded gzip and
Zstandard body bytes. Captures that cannot be decoded retain their recorded
bytes. Pruning verifies the pack against the source database. Raw SQLite
archives are verified byte for byte using SHA-256. If a viewer is reading a day,
pruning waits for a later scan.
Set `archive_after_days` and `prune_after_days` under
`[service.persistence]` to change these cutoffs.

Run `tokn-gateway requests migrate` to convert existing archives to the
configured format. The dry run measures the uncompressed pack
or SQLite payload, including for days whose SQLite source was already pruned.
Add `--commit` to compress, write, and verify the destination archives while
retaining each source. The terminal shows progress across all days, the current
stage's input progress, and separate input and output rates. Each completed day
prints one row with a colored status, the original archive size, and the
destination payload size. Decoded SQLite snapshots also show the database
SHA-256. A written destination reports its compressed size. Terminal rows
abbreviate the database hash, and redirected output includes the full hash and
byte counts.

`tokn-gateway requests prune` previews eligible SQLite files and alternate
archives. With `--commit`, it removes an alternate archive only when the
configured destination exists and verification confirms the copies agree.
When archives conflict, both commands report the files and retain every copy
for that day.

Maintenance jobs coordinate with each other through a directory-wide lock.
They lock each day separately while processing it, and skip days that are
busy. The gateway takes only the lock for the day it is writing, so
maintenance on older days can run alongside current request-history writes.

### Inspect request history

Open **Investigate** on the [local control page](#local-control-page) or in the
[Tokn Gateway desktop app](apps/desktop/README.md) to browse persisted requests
and sessions. The desktop app can also browse history while the gateway is stopped.
Both use the same viewer to read existing request-day databases, `sessions.db`,
and `usage.db` locally. For an indexed pack, it opens
the metadata snapshot as a private temporary SQLite database and seeks to the
chunks needed for a requested body. Whole SQLite snapshots (`.db.xz` and
`.db.zstd`) open through a private temporary database.

The Sessions view reads its list, semantic node tree, and selected-node content
only from `sessions.db`; opening it does not scan request history. Session and
node metadata load first, while message content is fetched only when a node is
opened. Large node responses use explicit message, part, and byte bounds, and
the viewer reports anything omitted or truncated. Database paths follow the
selected gateway configuration. The browser uses the serving gateway’s workspace.
For a different workspace, launch the desktop app with `TOKN_DESKTOP_CONFIG`
pointing to its configuration.

The Requests view opens on the most recent non-empty UTC day. It pages through
large days, supports provider, status, error, and text filters, and loads stored
headers or bodies only when their panel is opened. Empty or unreadable day files
remain visible in the day picker but cannot be selected.

The inspector never applies migrations. The writable gateway runtime migrates
databases when it opens them; to review or apply those migrations explicitly:

```sh
tokn-gateway migration
tokn-gateway migration --commit
```

## Accounts

Accounts are managed separately from `config.toml`.

```sh
tokn-gateway account add
tokn-gateway account list
tokn-gateway account status
tokn-gateway account show personal
tokn-gateway account refresh personal
tokn-gateway account switch
tokn-gateway account remove personal
```

### Choose active accounts

Run `tokn-gateway account switch` to edit accounts for one provider. The picker
opens inline below the command and scrolls through long lists. Earlier terminal
output stays visible. For Codex, skip the provider prompt and check the saved
tiers offline with these commands.

```sh
tokn-gateway account switch --provider codex
tokn-gateway account status --provider codex --no-quota
```

Every account has a checkbox. Type to filter by ID or label and use ↑/↓ to move.

| Key | Action |
| --- | --- |
| **Space** | Toggle `[x] active` and `[ ] fallback`. On a `[-] disabled` account, Space activates it. |
| **Tab** | Open advanced actions for the highlighted account. Use ↑/↓ and Enter to choose an action. |
| **Enter** | Save the provider's selection from the account list. |
| **Esc** | Go back one level or clear the current filter. At the provider list, Esc keeps the picker open. |
| **Ctrl+C** | Exit from any screen without saving. |

**Only this account** makes every other enabled account for the provider a
fallback, including accounts hidden by a filter. **Disable** removes the account
from rotation. **Enable as fallback** brings it back without making it active.
**Activate all enabled accounts** leaves disabled accounts alone.

Changes apply across profiles that use this provider. Passthrough continues
to use client credentials.

Enter saves the selection and closes the picker. A running gateway watches
the credential files and normally applies the change within about a second.
Requests already in progress keep their original selection.

For scripts, select accounts explicitly. Disabled accounts stay disabled unless
you name them or pass `--include-disabled`. On Unix, append `--reload` if the
script needs to wait for an immediate reload to be confirmed. A failed
reload leaves the saved selection in place and returns a nonzero exit code.

```sh
tokn-gateway account switch --only personal
tokn-gateway account switch --account personal --account work
tokn-gateway account switch --all --provider codex
```

### Credentials and usage

For Codex OAuth accounts, `account refresh` forces a token exchange and saves
rotated credentials. `account list` reports live usage percentages and reset
times for each quota window. `account status` shows a compact summary.
Both commands show the Codex credit balance when reported. If Codex only
reports availability, the credits field shows `available`, `none`, or
`unlimited`. If Codex omits credit information, the field stays hidden.

The commands refresh expired access tokens before checking usage. Use
`--provider ID` to filter accounts or `--no-quota` to skip network requests.

Non-interactive imports support `env`, `string`, `file`, `stdin`, and
provider-specific sources:

```sh
tokn-gateway account import --provider openai --from env --id openai
tokn-gateway account import --provider deepseek --from env --id deepseek
tokn-gateway account import --provider github-copilot --from gh --id personal
tokn-gateway account import --provider github-copilot --from copilot-plugin --id personal
```

Default environment variable names are derived from the provider id and
credential kind, for example `OPENAI_API_KEY`, `DEEPSEEK_API_KEY`,
`ZAI_API_KEY`, and `GITHUB_COPILOT_REFRESH_TOKEN`.

## Providers

| id | auth | primary endpoints |
| --- | --- | --- |
| `github-copilot` | GitHub OAuth refresh token | chat completions |
| `openai` | API key | responses |
| `codex` | OpenAI refresh token or API key | responses |
| `opencode-go` | API key | chat completions, responses, messages (model-dependent) |
| `deepseek` | API key | chat completions, messages |
| `llama-cpp` | API key | chat completions |
| `zai`, `zai-coding-plan` | API key | chat completions |
| `zhipuai`, `zhipuai-coding-plan` | API key | chat completions |

Provider ids are canonical config values. Z.ai and Zhipu coding-plan ids use
coding-plan upstream paths; the non-coding ids use the regular PAAS paths.

Official OpenAI routes use Responses upstream. Managed routes with
`operation = "translate_compatible"` accept Chat Completions and Messages client
requests and translate the response back to the requested API. Custom OpenAI-compatible
base URLs also support native Chat Completions.

In native v2, set the destination in `config.toml` under
`[providers.<id>]`. An omitted `base_url` uses the provider or driver default.
An enabled account with a conflicting URL in its credentials file triggers a
warning. The provider destination still wins. Inspect it before sending traffic
with `tokn-gateway smoke provider llama-cpp --format json`.

```toml
# In a config.toml with schema_version = 2
[providers.llama-cpp]
base_url = "http://127.0.0.1:8080/v1"
```

Manual account commands write account records to `auth.yaml`. Linked agents keep transferred
credentials in their own `auth.d/<agent>.yaml` fragment. The gateway loads both
locations as one account pool, while preserving the file that owns each account
when credentials are refreshed or removed.

```yaml
version: 1
accounts:
  - id: local
    provider: llama-cpp
    enabled: true
    tier: active
    auth_type: bearer
    api_key: unused
```

Accounts with conflicting destination URLs produce a warning. The gateway
uses the provider destination. Configure separate provider IDs to route
accounts to different upstream URLs.

## Commands

```text
tokn-gateway account add [--provider PROVIDER] [--id ID]
tokn-gateway account login [--provider PROVIDER] [--id ID] [--no-proxy]
tokn-gateway account import --provider PROVIDER --from env|string|file|stdin|gh|copilot-plugin [--id ID]
tokn-gateway account list [--provider ID] [--no-quota]
tokn-gateway account status [ID] [--provider ID] [--no-quota]
tokn-gateway account switch [--provider ID] [--reload]
tokn-gateway account switch --only ID [--include-disabled] [--reload]
tokn-gateway account switch --account ID [--account ID]... [--include-disabled] [--reload]
tokn-gateway account switch --all --provider ID [--include-disabled] [--reload]
tokn-gateway headers [--account ID]
tokn-gateway serve [--host HOST] [--port PORT] [--insecure-allow-remote] [--no-proxy]
tokn-gateway proxy env [--shell sh|bash|zsh|fish|pwsh]
tokn-gateway proxy shell [--shell /path/to/shell]
tokn-gateway proxy exec COMMAND [ARGS...]
tokn-gateway proxy ca path|show|regenerate
tokn-gateway usage [--since 24h] [--account ID] [--provider PROVIDER]
tokn-gateway config get|unset KEY
tokn-gateway config set KEY VALUE [--add]
tokn-gateway config list|edit|path
tokn-gateway config init [--yes] [--host HOST] [--port PORT] [--account SPEC]...
tokn-gateway agent list
tokn-gateway agent show codex-cli|opencode
tokn-gateway agent import codex-cli|opencode [--yes]
tokn-gateway agent link codex-cli|opencode [--profile NAME] [--mode MODE] [--yes]
tokn-gateway agent link opencode --use-main-accounts [--mode switch|exact|route|fuzzy] [--provider ID] [--provider-filter ID]... [--yes]
tokn-gateway agent sync codex-cli|opencode|--all [--yes]
tokn-gateway agent unlink codex-cli|opencode [--backup-id ID] [--legacy-root PATH] [--yes]
tokn-gateway migration [--commit|--rollback]
tokn-gateway update
tokn-gateway smoke provider|model|send ...
```

`config get`, `config set`, and `config unset` accept dotted paths through
both regular TOML tables and inline tables, including nested v2 policies:

```sh
tokn-gateway config get defaults.retry.policy
tokn-gateway config set defaults.retry.policy standard
tokn-gateway config set listeners.api.cors.allowed_origins https://app.example.com --add
```

Edits preserve surrounding comments and table layout. `set --add` appends to
an array or creates one. Set and unset validate the entire result before writing.
Invalid values, missing references and removal of required fields leave the
original file unchanged. Manage credentials with `account` commands.

`smoke provider` and `smoke send` require a `schema_version = 2` config.
`smoke provider` accepts a configured provider name, and `smoke send` runs a
request through the selected `llm_api` listener in memory. Pass `--listener`
when the config contains more than one LLM API listener. `smoke model` remains
a catalogue-only lookup and does not load the gateway config.
`smoke send --profile NAME` selects a profile-owned API mount, including its
custom path; when omitted, the default profile's mount is used. A missing
default or proxy-only profile is reported as an error.
Use `smoke send --provider NAME --model MODEL` to select a configured provider
within the profile's routing policy. With `--provider` omitted, `NAME/MODEL`
selects a named provider on capability and family routes, and bare model IDs
use the profile's normal routing. This also applies to the model in `--body-file`.

## Gateway configuration

`serve` compiles one v2 file and loads credentials from `auth.yaml` and `auth.d`.
Declare every API and forward-proxy listener in that file. The `--host` and
`--port` overrides work only with a single listener. The `--no-proxy` flag
disables outbound proxying for this run.

`config init` creates the following configuration.

```toml
schema_version = 2

[defaults]
retry = { kind = "recoverable", policy = "standard" }

[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"

[retry_policies.standard]
max_retries = 2
initial_backoff_ms = 100
```

At compile time, `[defaults]` creates `profiles.default` with its own account
pool and `routes.default`. The profile is exposed at `/v1` on every API
listener. Other profiles and pools remain independent. The shorthand cannot
be combined with an explicit `profiles.default` or `routes.default`.

An empty `[defaults]` selects any eligible provider, capability-based model
matching, compatible operation translation, automatic wire identity, and a
pool with the normal v2 settings. Omitted retry policy means **no retries**;
the init template explicitly preserves its two-retry policy. Optional fields
are `provider`, `providers`, `model`, `operation`, `wire_identity`, `retry`,
`account_pool`, and `binding`, using the v2 policy types. Account selection,
cooldown, TTL, and expired-session retention belong under
`[defaults.account_pool]`; provider restrictions use `defaults.providers`.

By default, Codex and GitHub Copilot accounts are available only to **switch**
routes. Managed routes with `provider = { kind = "any" }` and an omitted
`providers` list or `providers = ["*"]` exclude both drivers from discovery,
selection, and retries. This also applies to custom provider names using
those drivers. A model prefix or score cannot override the route policy.
Passthrough continues to use the client's own credentials.

To opt in to managed routing, name the provider in the route's `providers`
list or use a fixed provider. For example, `providers = ["openai", "codex"]`
under `[defaults]` limits that route to those two providers.

Keep listener settings, proxy bindings, CONNECT rules, and authentication in
the primary file. Use the authored keys with `config set`, for example
`defaults.account_pool.session_ttl_secs` or `defaults.retry.policy`.
Startup and reload apply the same expansion and validation.

Profiles own account pools and API exposure; routes define reusable managed
or relay policy and provider restrictions. For example:

```toml
[profiles.work]
route = "coding"
account_pool = { accounts = ["work-primary", "work-backup"], session_ttl_secs = 1800 }
binding = { endpoints = ["chat_completions", "responses"] }

[profiles.personal]
route = "coding"
account_pool = { accounts = ["personal"] }
binding = { path = "/my/api" }

[routes.coding]
kind = "managed"
providers = ["openai", "deepseek", "opencode-go"]
provider = { kind = "any" }
model = { kind = "capability" }
operation = "translate_compatible"

[model_scores."gpt-5.6-luna"]
opencode-go = 100

[model_scores."gpt-*"]
openai = 10
```

Both profiles reuse the route while keeping independent round-robin,
cooldown, and session-affinity state. Omitting `account_pool` on a managed
profile uses the normal pool defaults and all eligible accounts. A route's
optional `providers` list restricts configured provider IDs; a fixed provider
or destination must also be in that list. Existing managed/relay, model,
operation, credential, and retry semantics are unchanged.

Top-level `model_scores` supplies sparse provider preferences to managed routes.
Keys may be exact model IDs or prefix patterns with one trailing `*`; `*` alone
matches every model. For each provider, an exact rule wins, followed by the
longest matching prefix that mentions that provider. Omitted providers default
to `0`, so adding one preference does not require enumerating every eligible
provider. Equal-scored healthy accounts retain round-robin behavior. Account
tier, session affinity, cooldown, route provider restrictions, and endpoint
compatibility still apply; provider-qualified requests do not use these scores.

Automatic routing checks the profile's pool and route for providers that
advertise the requested model. If any do, only those providers can receive
the request, including retries. If none do, the gateway may send the unknown
ID to a compatible endpoint. Fixed-provider and provider/driver-qualified
requests use their explicit destination. Named families try discovered members
in their configured order. Access and endpoint restrictions always apply.

When every eligible account is cooling down, the gateway returns HTTP 503
(`service_unavailable`). Failures during the same cooldown share one deadline.
Connection failures before an HTTP response leave account health unchanged.
When retries are enabled, a managed request tries another eligible account
if available and can retry the same account otherwise.

All API-capable profiles are visible on every `llm_api`
listener. Named profiles default to `/{profile}/v1`; `default` uses `/v1`.
`binding.path` replaces this mount, without keeping an implicit alias.
`binding.endpoints` accepts only `chat_completions`, `responses`, and
`messages`: omitted means all three, and `[]` disables generation entirely.
Disabled endpoints return 404 and never fall through to another profile.
`GET <mount>/models` and `GET <mount>/providers` remain available automatically,
scoped to that profile's accounts, route, and the client's permissions.
Paths and endpoint lists can reload without restarting listeners.

Forward proxies select profiles using host bindings and a default action.
Original-destination relays are proxy-only and cannot declare an API binding.
A fixed-provider relay using client credentials gets an API mount by default
and has no account pool. Top-level `[[bindings]]` entries are for forward
proxies only. Profiles own pools and API bindings. Routes own provider
restrictions.

A relay with `credentials = { kind = "account_pool" }` runs in `switch` mode.
The gateway replaces client credentials with the selected account's key and
any required account identifier. It removes proxy, connection and internal
routing headers, along with client cookies and account selectors. The client
keeps control of its version, protocol headers, routing hints and request
body, including the service tier on Codex compactions. Managed routes still
apply provider-specific request and header transformations.

For example, after `tokn-gateway account login --provider github-copilot`,
add this switch profile to expose Copilot at `/copilot/v1` while keeping the
default managed route separate.

```toml
[profiles.copilot]
route = "copilot"

[routes.copilot]
kind = "relay"
destination = { kind = "fixed_provider", provider = "github-copilot" }
credentials = { kind = "account_pool" }
```

`[service.logging]` supports `level`, `format`, `target`, `dir`, `ansi` and
`include_spans`. Logging defaults to compact stderr and daily files under the
gateway logs directory. `RUST_LOG` takes precedence over the configured level.

Native v2 API listeners support opt-in CORS:

```toml
[listeners.api.cors]
enabled = true
allow_localhost = false
allowed_origins = ["https://app.example.com"]
```

CORS remains disabled when omitted or when `enabled = false`; enabling it
requires an exact HTTP(S) origin allowlist, `allow_localhost = true`, or both.
Localhost permission includes `localhost`, subdomains of `.localhost`,
`127.0.0.1`, and `[::1]` on any port. CORS does not apply to forward proxies.

Allowed origins can call the inference and discovery endpoints, including
profile-prefixed paths. Browser preflight does not require an API key, but
actual requests retain client authentication and routing policy. Cookie-based
CORS credentials are not enabled. Health and admin endpoints never receive
CORS permission. Origin permissions can reload without restarting the listener;
invalid edits leave the current permissions and generation unchanged.

Session affinity defaults to 18,000 seconds. Set `session_ttl_secs` in the
account pool to change it. `session_expired_retention_secs` controls how long
to keep expired entries. Set both values to zero to disable affinity.

The gateway watches the selected configuration file, `auth.yaml`, and
`auth.d/*.yaml`, including new and removed files. It checks every 500 ms
and waits for two matching snapshots before reloading. Rewriting a file with
identical contents leaves the current generation in place. A rejected edit
keeps the previous generation active. Correct the files to trigger another
attempt. The gateway validates pending configuration and credential changes
together, so a restart-only edit also holds up an account switch.

To request an immediate reload, use `tokn-gateway reload` on Unix or
`POST /admin/config/reload` on a loopback-bound `llm_api` listener.
Ordinary client keys do not authorize gateway administration. HTTP reload
requests require the explicit `x-tokn-admin: reload` header to prevent ambient
browser requests from triggering them.

```sh
curl -X POST http://127.0.0.1:4141/admin/config/reload \
  -H "x-tokn-admin: reload"
```

A successful reload replaces routes, bindings, profiles, retry policies,
providers, account pools, accounts, discovery data, and forward-proxy routing
rules as one generation across every listener. Requests already admitted keep
their previous generation. Invalid configuration returns `422`. Changes that
require a restart return `409`. In split mode, a frontend that cannot apply one
configuration to both processes also returns `409`. Both responses leave the
active generation untouched.
If the worker loses its acknowledgment connection after publication, the frontend
returns `503` and identifies the generation it published. Check worker status
before retrying.

In split mode, the frontend needs one current worker that supports reload
and reads the same configuration and credentials. Automatic reload retries
while waiting for the worker to connect or for an A/B rollout to finish
and previous workers to drain.

Listener ids, kinds, bind addresses, client authentication, and proxy TLS/CA
settings require a restart. Service-level outbound transport, request limits,
persistence and logging settings also require a restart. A forward-proxy listener's
`request_body_max_bytes` is request policy and can reload. A native config with
only `forward_proxy` listeners, or with no loopback `llm_api` listener, has no
HTTP reload endpoint at `/admin/config/reload`. On Unix use `tokn-gateway reload` via the control socket.

Native v2 retries are opt-in route policy. Define a bounded exponential
backoff policy once, then reference it from each route that may retry:

```toml
[retry_policies.standard]
max_retries = 2
initial_backoff_ms = 100

[routes.default]
kind = "managed"
provider = { kind = "any" }
model = { kind = "capability" }
operation = "translate_compatible"
retry = { kind = "recoverable", policy = "standard" }
```

Only recoverable send failures consume the retry budget. Managed requests are
buffered and use `kind = "recoverable"`. Opaque relay routes must either use
`kind = "safe_methods"` (GET, HEAD, OPTIONS, and TRACE only) or explicitly
acknowledge body replay with `kind = "buffered"`; omitting `retry` means
`never`. Policies accept 1–10 retries and an initial backoff from 0–60000 ms.
The default route from `config init` uses two retries with an initial backoff
of 100 ms.

Every mounted profile serves `GET <mount>/providers` and `GET <mount>/models`
alongside its enabled inference endpoints. Discovery is derived from the
profile's accounts and route restrictions, filtered by the authenticated
key's provider allowlist. Model discovery combines eligible upstream account
listings with models.dev metadata; live records take precedence for duplicate
IDs. When the selected
profiles use different routing policies, the response reports
`"route_mode": "mixed"` and lists the individual values in `route_modes`.

While `serve` is running, model discovery refreshes at startup and periodically
using the configured outbound transport. Upstream model lists refresh every five
minutes, and models.dev refreshes daily. Successful downloads update the running
gateway without a restart. Failed, empty, or timed-out refreshes retain the last
usable data. Upstream paths belong to each driver: OpenAI uses `/v1/models`,
while Codex uses its own model endpoint.

```toml
[service.models]
enabled = true
upstream_refresh_seconds = 300
catalogue_refresh_seconds = 86400
request_timeout_seconds = 30
```

These settings require a restart to change. Background refresh stops with the
server; one-shot commands such as `smoke send` do not start a refresh worker.
Embedded users can retain the guard returned by `LiveRuntime::start_model_refresh`
for their server lifetime and call `shutdown` when serving ends.

## Agent integration

### Launch a session

Use [`tokn-agent`](apps/tokn-agent/README.md) to run Codex or OpenCode through
an existing API profile or forward proxy. The standalone Bun CLI applies
settings to the launched process. It requires no account import or agent link.

```sh
tokn-agent codex --via proxy
tokn-agent opencode --via api --profile work
tokn-agent models --profile work
```

### Persistent gateway bindings

`agent link` writes the desired binding to `agent.yaml` and generates native
v2 profiles and routes in the selected `config.toml`. An explicit `work.toml`
uses `work.agent.yaml`. Only agent commands read this sidecar.
The running gateway automatically picks up the resulting v2 profiles.

Use a single fixed loopback `llm_api` listener with `client_auth = "none"`.
The generated clients use a placeholder key and cannot authenticate to
a `local_keys` listener. A new link defaults to `route`. A later link or sync
keeps the binding's mode if you omit `--mode`. Use `exact` with OpenCode for
provider-qualified model IDs, `fuzzy` with a family policy, or `switch` for
a fixed-provider relay. The generated routes use no retries by default.

An OpenCode binding that uses the gateway's accounts can look like this.

```yaml
schema_version: 1
agents:
  opencode:
    mode: route
    profile: opencode
    account_source: main
    provider_filter:
      - openai
      - deepseek
    sync: true
```

Edit the desired binding in `agent.yaml` and run `agent sync`. The link
manifest records the generated profiles and routes. Sync and unlink check
their contents before changing them and preserve unrelated gateway settings.

When an agent-owned link transfers credentials, its `auth.d/<agent>.yaml`
fragment forms a separately backed up and restored credential bundle; the shared
root `auth.yaml` stays unchanged. An agent-owned link requires at least one
importable local credential and never falls back to the main account pool.
`--use-main-accounts` creates no auth fragment: OpenCode keeps its local
credentials unchanged and routes selected providers through the gateway's
existing account pool. `--provider-filter` is repeatable;
if it is omitted, the link discovers all enabled providers in the effective
main account pool. `agent sync` repeats that discovery and retains an explicit
filter when one was configured. Because the link does not edit OpenCode's local
auth, its direct providers remain available alongside the gateway-published
providers. A `switch` link requires a single target `--provider` or a fixed
default provider supporting OpenCode's Chat Completions endpoint. The binding
stores that choice in `agents.opencode.provider`. Use `provider_filter` for
main-account `route`, `fuzzy`, or `exact` bindings. The two settings are
mutually exclusive. Codex CLI requires agent-owned credentials. To change
the account source of a link, unlink it and link it again. To move a pre-`auth.d` imported
link, unlink it first so its local credentials are restored, then link it again.
Manifests written by older versions may contain paths relative to the directory
where the link command ran. Unlink refuses to guess that directory; pass the
original directory explicitly with `--legacy-root`. The directory itself no
longer needs to exist. A legacy chain containing more than one relative-path
manifest is refused because each link or sync invocation may have used a
different working directory and one root cannot resolve that chain safely.

OpenCode publication follows the route mode. `route` and `fuzzy` publish one
`tokn-router` provider with a deduplicated model list. `exact` uses the same
provider but publishes provider-qualified model IDs such as
`tokn-router/deepseek/deepseek-chat`. `switch` publishes pinned providers
such as `tokn-router-openai`. Managed modes use one shared profile. A
`switch` link uses one pinned profile for main accounts or one profile per
provider for agent-owned credentials. OpenCode can still use an existing
custom selection for providers without a static model list. The link warns
when it cannot populate the model picker.

Agent-owned links also check global OpenCode agent and command Markdown files
before transferring credentials. A `model` frontmatter entry that still names
a transferred provider blocks the link and reports its generated replacement.
Project-local `.opencode` Markdown files cannot be discovered by a global link,
so update those model references to the generated `tokn-router` namespace
manually; the link plan prints this reminder.

## Proxy Mode

Add a `forward_proxy` listener to the same configuration as the API. This
example tunnels CONNECT traffic unchanged and rejects plain HTTP requests.

```toml
[listeners.proxy]
kind = "forward_proxy"
bind = "127.0.0.1:4142"
client_auth = "none"
default_http_action = { kind = "reject" }
default_connect = "tunnel"
```

Start the configured listeners with `tokn-gateway serve`. In another shell
run `eval "$(tokn-gateway proxy env)"`. The proxy helpers require exactly one
forward proxy. With TLS interception enabled, use `tokn-gateway proxy ca show`
to inspect the local CA.

The environment includes these variables.

- `HTTPS_PROXY` and `HTTP_PROXY`.
- With TLS interception, `SSL_CERT_FILE`, `CODEX_CA_CERTIFICATE`,
  `REQUESTS_CA_BUNDLE`, `CURL_CA_BUNDLE` and `GIT_SSL_CAINFO` point at a
  merged system-root and gateway CA bundle. `NODE_EXTRA_CA_CERTS` points
  at the gateway CA certificate.
- `NO_PROXY` for local loopback addresses.

Use `proxy shell` for an interactive shell or `proxy exec` to run any
executable with the gateway's proxy and CA settings.

```sh
tokn-gateway proxy shell
tokn-gateway proxy exec curl https://api.openai.com/v1/models
```

### Migrating agent shortcuts

The gateway no longer includes the `proxy codex`, `proxy opencode`,
`proxy pi` or `proxy run` presets. Existing `tokn-gateway agent` bindings
and recovery commands are unchanged.

| Intent | Command |
| --- | --- |
| Run an isolated Codex session | `tokn-agent codex -- --model gpt-5` |
| Run an isolated OpenCode session | `tokn-agent opencode -- run "Explain this project"` |
| Keep a native client's default behavior | `tokn-gateway proxy exec codex` or `tokn-gateway proxy exec opencode` |
| Run Pi | `tokn-gateway proxy exec pi --mode json` |
| Run an npm package | `tokn-gateway proxy exec npx -y @earendil-works/pi-coding-agent --help` |

See [`tokn-agent` proxy mode](apps/tokn-agent/README.md#proxy-mode) for
isolated sessions, shared services and an example that keeps Codex Remote
Control on an encrypted tunnel.

## Version switching and A/B tests

Version switching uses separate frontend and worker processes on Unix.
On Windows, `tokn-gateway serve` runs the router in-process.

`tokn-gateway frontend` owns the configured public listeners.
`tokn-gateway worker start` registers a worker and takes all new requests;
previous workers exit after their pending requests and streams drain.
`tokn-gateway serve` starts both parts and reuses an existing frontend.
Persistent intercepted CONNECT connections stay open across switches.
Ctrl-C marks the attached worker exiting and promotes an available stale worker;
existing requests finish before exit. Press Ctrl-C again to exit immediately.

The desktop app also runs `tokn-gateway serve`. Stop retires the app's worker and
releases the frontend's listening ports when the app owns it exclusively. If an
independent worker has joined, the frontend stays up to serve it.

Use `worker start --ab-test` or `serve --ab-test` to ramp a new worker from
10% toward 90% over 24 hours, then switch to 100% and drain the baseline.
Set `--ab-test-duration 72h` for a longer ramp, or `--ab-test-policy rollout.toml`
for custom stages. Policies are initialized at worker startup and stay fixed.
Use `worker start --candidate` for A/B experiments with manual traffic weights.
See [request-level version dispatch](docs/version-dispatch.md) for commands,
configuration, compatibility, and process lifecycle.

## Embedded SDKs

The Python and TypeScript SDKs run the Rust routing engine inside your process
and use the same configuration and credentials as the gateway. Install the
Python SDK with `python -m pip install tokn-requests` (import `tokn_requests`)
or the TypeScript SDK with `npm install @tokn-ai/requests`.

See [SDK usage](docs/sdk.md) and [SDK releases](docs/sdk-release.md).

## Desktop app

The [Tokn Gateway desktop app](apps/desktop/README.md) runs on macOS.
It shows local gateway activity, manages an app-owned gateway process, and edits
validated routing configuration. Run `pnpm desktop` from that directory.

## Development

| Directory | What lives here |
| --- | --- |
| `core/` | Shared types, policy, configuration, authentication, the model catalogue, and transport contracts. |
| `providers/` | Upstream drivers for Copilot, DeepSeek, llama.cpp, OpenAI, OpenCode, and Z.AI. |
| `endpoints/` | Chat Completions, Responses, and Messages schemas, shared endpoint types and macros, and cross-endpoint conversion. |
| `services/` | Account management, request execution, gateway routing and proxying, and SQLite persistence. |
| `apps/` | The gateway CLI (`gateway-cli`), Bun agent launcher (`tokn-agent`), desktop app (`desktop`), Rust SDK (`sdk`), and Rust re-export crate (`tokn`). |

The Python and TypeScript SDK bindings live in `bindings/`. The desktop app
has its own Cargo workspace under `apps/desktop/src-tauri`.

The root Bun workspace covers `apps/tokn-agent` and `scripts`. Desktop
and the TypeScript SDK keep their own pnpm installs. Run these commands
from the repository root to check both Bun packages and build the launcher.

```sh
bun install --frozen-lockfile
bun run check
bun run test
bun run build:agent
```

To check the Rust workspace, run the following commands.

```sh
cargo fmt --all
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
```

Schema snapshots track the active release line in `VERSION`. If `VERSION` is on
`v0.2.x`, keep snapshot updates on the existing `v0.2.0.sql` files.

## License

MIT.

## Inspiration

Inspired by [`sub2api`](https://github.com/Wei-Shaw/sub2api).
