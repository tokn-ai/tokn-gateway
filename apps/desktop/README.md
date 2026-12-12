# Tokn Gateway desktop app

A macOS-first local control panel built with Tauri 2, React and TypeScript.

## Run locally

Install Rust, Xcode command-line tools, Node.js 22+ and pnpm. From this directory:

```sh
pnpm install --frozen-lockfile
pnpm desktop
```

`pnpm desktop` builds the repository's gateway, prepares the Tauri sidecar, then
launches the app. `pnpm bundle` builds a release gateway and an unsigned
`Tokn Gateway.app` under `src-tauri/target/release/bundle/macos`. Signing/notarization
and distribution are not configured yet. Builds currently target the host's macOS
architecture.

To regenerate platform icons, run
`pnpm tauri icon src-tauri/icons/source.svg --output <directory>`. The window
toolbar uses the same source.

The desktop Rust crate has its own workspace and lockfile so headless gateway
builds do not require WebKit/GTK or other desktop libraries.

## What the app manages

- **Activity** opens first. Browse requests by UTC day, filter for errors,
  or jump to the latest error or a model's latest request. The timeline and
  summary cover only the requests loaded so far. Selecting a time interval
  opens its latest error, or its latest request if there were no errors.
  Inspect messages, tool definitions, headers and bodies, or switch to Sessions
  to browse conversation trees and usage. History is read-only.
- **Usage** shows request and token totals by model for the past 24 hours.
  Choose a 7-day or 30-day chart, or view the 365-day calendar with current
  and longest streaks. Select an active UTC day to open its request log.
- **Gateway** shows the default API base URL, configured listeners, frontend
  process, registered workers, traffic weights and in-flight requests.
  Start and stop the gateway process owned by the app or reload the saved
  configuration through the private control socket. The window toolbar shows
  status and ownership and lets you copy the API base URL from any page.
- **Accounts** groups accounts by provider. Filter by provider and activation,
  edit labels and active/fallback/disabled state, or remove an account.
  **Status & quota** opens the Credentials tab. Check authentication and live
  provider quota on demand, separately from recorded local usage. Add accounts in
  a floating modal with device-code login or supported credential imports (paste, environment, file,
  and provider-specific sources). Device login shows progress and can be cancelled.
  Stored credentials are never returned to the frontend; pasted credentials are
  cleared from the form when submitted. Account IDs are optional. When omitted, the app uses the provider username,
  upstream account ID, or provider name, adding a numeric suffix if needed.
  Explicit IDs must be unique.
  Changes preserve auth-store shards and attempt to reload a running gateway;
  failures clearly distinguish saved credentials from unapplied runtime changes.
  Token refreshes are persisted before quota probes, including when quota fails.
  Quota checks are on demand and report unsupported/unavailable separately from zero.
- **Routing** shows how saved profiles connect to routes and targets.
  Inspect model scores and the source of each setting.
  Edit section-level TOML for the default policy, profiles, routes, scores, retries,
  and proxy routing rules. Legacy configurations expose their corresponding sections.
- **Configuration** provides controls and section-level TOML for listeners,
  providers and service settings. Stored credentials stay in their original locations.

Routing and Configuration share a draft and saved-file revision. Both pages
show which sections have unsaved edits. **Validate** checks the combined draft.
**Save all changes** uses a locked, atomic write that preserves untouched sections.
If the file changes on disk, refresh can keep drafts for sections that are unchanged.
**Apply to gateway** reloads the saved file through the gateway's private control
socket. The app reports changes that require a restart and retains the saved file
if reload fails.

Activity reads live daily databases first. After pruning, it can browse
Zstandard and XZ archives offline using private temporary SQLite snapshots.
Opening Activity never creates or migrates a database. Its Lit components use
isolated styles and native Tauri commands. They load headers and bodies on
demand without running a separate inspector listener.

Pages load on their first visit and retain their state and scroll position when
switching pages. Use Command/Ctrl + 1 for Usage and Command/Ctrl + 2 for Activity.
Shortcuts 3 through 6 open Gateway, Accounts, Routing and Configuration in order.
Shortcuts work when focus is outside an editor and no dialog is open.

Account drafts survive closing the panel, account selection and filtering.
The list marks each unsaved account. Press Escape or click the backdrop to return
to the list. Dismissal is disabled during account operations.

The app uses `~/.tokn/router/config.toml` and the normal auth store. It supports both
legacy and v2 configuration with a fixed loopback API port. It does not migrate
configuration on launch. Legacy fragments are included in validation and
revision checks; the editor lists them because their profiles/scores can override
primary settings. Fragment editing remains in the CLI. Use the CLI to initialize
a workspace first. Config errors appear in the app.

The app starts its bundled gateway with `serve` and reports readiness once the
worker registers with its frontend and the API passes a health check. Stop and
Quit close the supervision pipe so the gateway drains its worker and shuts down
the frontend it started. An unexpected desktop exit also closes the pipe.
The app leaves an existing frontend and its workers under their original owner's
control. If an externally started worker takes over the desktop frontend, the
app's worker retires and the toolbar reports external ownership. The frontend and
replacement worker continue serving after the app stops or quits.
When an external candidate is attached, Stop retires the desktop worker and the
frontend continues serving through the candidate.
Apply uses the same local control operation as `tokn-gateway reload` on managed
and external frontends started with the selected configuration. A frontend with
one active worker can reload from a shared configuration source. During a rollout,
or after a restart-only change, the frontend reports a conflict. Gateway logs use
the configuration's existing logging setup. The app shows the last 8 KiB of
stderr when the managed gateway exits unexpectedly.
The webview has no shell or filesystem plugin permissions.

## Isolated local testing

Set `TOKN_ROUTER_HOME` to an absolute temporary directory before launching to
isolate the configuration, auth store, and default data paths. The gateway
sidecar inherits this setting. `TOKN_DESKTOP_CONFIG` can select an explicit file
within that directory. Use a synthetic configuration with a free loopback port.
Merely launching the app does not start a gateway.

```sh
pnpm build
pnpm test
pnpm prepare:gateway
cargo fmt --manifest-path src-tauri/Cargo.toml --all
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets --all-features -- -D warnings
```

Also run repository formatting and Clippy as described in `AGENTS.md`. Native
checks need permission to bind loopback sockets for process ownership tests.
Manually check start/stop, external ownership, invalid/stale routing edits,
reload failure, request filters, lazy payloads, session trees and empty/unavailable databases before release.

To exercise the real frontend and worker on temporary listeners, including Apply,
port release, abrupt termination and external worker takeover:

```sh
TOKN_DESKTOP_TEST_GATEWAY="$(pwd)/../../target/debug/tokn-gateway" \
  cargo test --locked --manifest-path src-tauri/Cargo.toml -- --include-ignored
```

`tokn-gateway inspect` and the standalone `tokn-router-inspect` crate have been
removed. Use the desktop **Activity** screen instead. The inspector's existing
frontend checks now run from this package; native tests are still run locally.
UI navigation discards cancelled native query results; a database read already
in progress finishes on a blocking worker rather than interrupting SQLite.

Use the toolbar to collapse the sidebar. It also switches to icons in narrower
windows. Appearance is at the bottom of the sidebar. System follows the operating
system, while Light and Dark override it. The preference is saved locally and
applies to every page.
