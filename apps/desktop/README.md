# Tokn Gateway desktop app

Tokn Gateway shares one React and TypeScript interface between the macOS
Tauri app and the [local control page](../../README.md#local-control-page)
on the gateway’s API listener.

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

## Browser build

Run `tokn-gateway serve` and open [http://127.0.0.1:4141/](http://127.0.0.1:4141/).
Both hosts use the same pages and the commands in `services/control`. The
desktop app uses Tauri IPC. The browser sends same-origin JSON requests
to the local listener. Its configuration and account paths come from that
gateway process. Only Tauri manages the bundled process and accepts imports
from files, environment variables or other local applications.

After editing the UI, run `pnpm build:control` here and rebuild the gateway
binary. The Vite control build writes the HTML and compressed assets in
`apps/gateway-cli/control`. Commit those files with the source changes so
Cargo and Docker can build the gateway without installing frontend tools.
CI runs `pnpm build:control --check` to compare the generated content.

## Monitor requests

**Live** opens by default. It shows requests started in the last five minutes
and pins ongoing requests at the top, even when they started earlier.
The summary shows the in-flight count, combined receive rate,
median recorded time, reported tokens and errors. Search by model, provider,
account, endpoint, request ID or status. **Pause** freezes the window until
you resume. Select a saved row to open that exact attempt in **Investigate**.

The bracketed text icon beside a model marks context compaction. The
lightning bolt marks **Fast** when the prepared outbound request uses the priority
service tier. Each indicator can appear on its own or alongside the other.
Older workers and recordings may lack priority metadata.
The picture icon marks an **Image input** in the current user message or
latest batch of tool results. Hover to see how many images came from each
source. A picture with a plus marks image generation, edits and variations.
Edits and variations can show both icons. Search for **Image input** or
**Image generation** to find these requests without losing their operation.

In Responses requests, trailing text-only developer notes leave the current
tool batch intact. Replayed images can still contribute to token totals.
Older recordings with a confirmed input show the picture without a count.
Token usage and older purpose labels alone cannot establish a current input.
Hover over a token count to see any reported image and text subtotals.

**LLM only** starts on and applies to the list, filter counts and summary.
Turn it off to include other HTTP traffic. Live remembers the choice on this
device. Chat completions, messages, responses, routed compaction calls and
routed `/images/edits`, `/images/generations` and `/images/variations` requests
qualify even when they fail. A model name alone does not qualify a request.
Codex calls to `/backend-api/transcribe` also appear with **LLM only**
enabled. Look for the microphone or search for **Transcription**. The
operation is identifiable even when the gateway has no model or token data.
**Approval** identifies Responses requests for the `codex-auto-review` model.
**Web** groups queries, page opens, link clicks and finds sent to the Codex
`/backend-api/codex/alpha/search` endpoint. Both appear with **LLM only**
enabled. Live shows a shield for Approval and a globe for Web. Older workers
can show Web once the matching request is saved.
When workers report only an aggregate count, Live shows a dash for the
unknown LLM count. Turn off **LLM only** to see the gateway total.

Live reads the private worker sockets once a second while visible. Each
worker reports up to 128 ongoing requests, then the newest completions
that fit in its 512 KiB snapshot of labels, identifiers and counters.
If recording is disabled, very busy workers can omit older completions.
The receive rate uses bytes divided by elapsed time after the first 50 ms,
as in the terminal.

The gateway total covers all workers. Filter counts reflect the rows that
match your search. **In flight** includes only attempts confirmed by worker
progress. When only counts are available, Live keeps **Recent** visible and
refreshes saved requests every second during traffic. A **Recorded** row
has no completion time, even if it already has an HTTP status. Live resumes
the selected filter when progress returns.

Older workers need an upgrade to report individual requests. Live reads
all saved requests in the window across UTC midnight and looks up older
ongoing attempts by start time and ID. When no live rows are available,
**Median speed** uses recent requests with timing and size data.
Speeds from saved response sizes are estimates. Missing timings or sizes
display as a dash. No archives are unpacked for Live.

## Investigate an exchange

**Investigate** opens the latest failure among the loaded requests, or the
newest request if none failed. An explicit request or session link takes
precedence. Pick a UTC day, search, or jump to a time on the request timeline.
The timeline and summary cover the entries loaded so far. Use **All types**
to filter by **Text**, **Image**, **Web**, **Audio** or **Approval**.
Text includes ordinary conversations and compaction. Image includes edits,
generations and variations. Audio includes Codex transcriptions.
Use **Filters → Has image input** to find images supplied in the current
request, including tool results. Combine it with any type, such as Approval,
or with **Errors only**. Individual messages show their own image counts.

Each row shows the endpoint, model, provider and account when recorded.
Web rows initially show **Web**. Investigate reads the saved commands for
that page in the background and labels each request **Web query**, **Web
fetch** or **Web query + fetch**. If the commands are unavailable, the
label stays **Web**.

The request header shows the outcome, timing and available token counts.
A dash indicates a missing measurement. **Open session** jumps to the
request in the session tree when available.

- **Conversation** opens on the latest exchange. Expand **Earlier messages**
  to see older inputs. Select a message for its full text and raw data.
  Expand a message containing images or an **Image generation** call to see
  its recorded images. Declaring a tool alone does not count as a generation.
- **Approval** shows the reviewed command and its justification above the
  conversation. The recorded reply supplies the decision, risk, user
  authorization and rationale when available. A successful HTTP response
  can still contain a denial. Missing decisions stay unknown.
- **Web** shows query and fetch counts, individual actions and recorded
  results. A request that searches and opens several pages counts once.
- Direct image requests open on the **Image edit**, **Image generation**
  or **Image variation** tab. Compare the source and result side by side.
  Use the arrows on each preview to browse that side independently, or
  jump to a specific image or mask using its menu. Previous is disabled
  on the first image and Next on the last. Click a preview to enlarge it.
  The left and right arrow keys also stop at each end in the enlarged
  view. Press Escape to close it. The prompt, image settings and image and text
  token counts appear when recorded. The viewer reads saved JSON and
  multipart form uploads and complete results from JSON or event streams.
  It only previews embedded PNG, JPEG, WebP and GIF data. It never fetches
  remote URLs or file references.
- **Tools** lists the tool definitions sent with a model request. Expand
  one to read its description, parameter types, required fields and original
  definition. For a namespace, open the group and select a tool inside it.
- **Transcription** shows the text returned by `/backend-api/transcribe`.
  **Empty transcript** means the response contained a blank text field.
  **Transcript unavailable** means the field could not be read from the
  capture. Choose **Load audio** to play a saved WAV or MP3 upload and
  see its format, size and duration. This reads the local multipart capture
  on demand, up to 10 MiB. It never fetches a remote audio reference.
  Leaving the request or switching pages stops playback.
  Other HTTP requests have an **Overview** in place of Conversation and Tools.
- **Payloads** follows the client request to the provider and back. Open
  individual headers or bodies to load them. For a failure, the shortcut in
  the error message jumps to the relevant response.
- **Metadata** groups request details, token and cache usage, and the raw
  request parameters, context, usage and stored record.

To investigate a routing decision or a failure, use the request context.

1. Open **Context** in the toolbar to see the recorded provider, model,
   account and routing decision when available.
   Open **Status & quota** to check the account on demand. Changing an
   account's active, fallback or disabled state affects every profile that
   uses the account.
2. Compare the recorded exchange with the saved policy. The app looks for
   recorded identifiers or an unambiguous API path. When that information is
   missing, choose a profile manually. **Edit policy** opens the corresponding
   TOML section beside the conversation. A saved policy can differ from what
   ran previously or what the gateway currently has loaded.
3. Retry in the original tool. For a failure with a session ID, **Check for
   later requests** looks for a newer entry in that session on the same UTC
   day. It cannot establish whether a later request was a retry. History
   stays read-only and the desktop app never resends a request.

## Explore routing and trends

- **Routing** maps saved profiles to routes, targets and account selections.
  Select a shared route to see which profiles use it. Choose a profile to
  copy its API address or jump to its source. Inspect model scores or edit
  section-level TOML for defaults, profiles, routes, scores, retries and proxy
  routing rules.
- **Trends** uses one period for daily activity, model usage, images,
  transcriptions, approvals and Web requests. Choose 7, 30 (default) or 365
  UTC dates including today.
  Pick model requests, reported tokens or request database size to chart it.
  The year view displays a calendar. Older days load progressively. Switching
  periods reuses loaded days, and **Refresh** reads the latest data.

  Selecting a date leaves the period totals unchanged. **Analyze errors**
  checks the newest 100 log entries for that date. **Open errors** opens
  the day's failures in Investigate.

  Choose **Investigate** on a request type or a model row
  to open the current UTC month. The calendar includes all matching dates
  this month, even before the reporting period, plus earlier dates in that
  period. Dates without matching activity or a saved request log are disabled.
  Hover or focus a date to preview its counts. Select a day to open the
  filtered request list without changing the chart selection or totals.

  Database sizes reflect files currently on disk for the selected dates,
  including compressed archives and SQLite write-ahead logs. The storage
  footer covers all dates, including the usage and session databases.

  **Image activity** separates requests with image input from image operations.
  Each group has its own **Investigate** calendar. A request in both groups
  contributes once to the combined request and token totals. Usage covers the
  whole request, including any conversation context. The breakdown covers
  only reports with separate counts. A dash means the count was unavailable.
  These requests and tokens are already included in daily activity.

  Older gateways may omit usage from compressed responses. For successful
  direct image requests, Trends checks matching saved responses for missing
  counts without writing to either database. Older conversations appear in
  this breakdown only if they have image metadata. Open an individual
  conversation in Investigate to see any captured images.

  **Transcriptions** counts completed Codex transcription requests in the
  same period. Median and P95 measure request latency. Trends
  reads the request history one day at a time, including archived responses,
  and distinguishes returned text, empty text, missing results and failures.
  It leaves model usage and token totals unchanged. Use **Refresh** to
  include newly completed requests.

  **Approval requests** shows accepted, rejected and failed reviews.
  A request error or non-2xx response counts as a failure even if a decision
  was recorded. Successful reviews with no saved decision remain unknown.

  **Web requests** counts each search as a query and each open, click or
  find as a fetch. A batch counts as one request and can include several
  actions of either kind. Actions include attempts in failed requests.
  The failed count measures requests.

  Both cards include median and P95 latency and reported tokens. These
  requests already count toward daily and model totals. Trends reads saved
  decisions and commands one day at a time, including archived dates.
  Hover over a date in Investigate's calendar to see that day's counts.

## Manage the gateway

Open these controls from the toolbar. Closing the panel returns to your
previous workspace and selection.

- **Gateway** shows the default API base URL, configured listeners, frontend
  process, registered workers, traffic weights and in-flight requests.
  Start and stop the gateway process owned by the app or reload the saved
  configuration through the private control socket. The window toolbar shows
  status and ownership and lets you copy the API base URL from any page.
- **Accounts** groups accounts by provider. Filter by provider and activation,
  edit labels and active/fallback/disabled state, or remove an account.
  **Use only** activates the selected account and moves the other active
  accounts for that provider to fallback. The editor lists affected accounts
  even when the directory is filtered.
  **Last 24h** shows the requests and tokens recorded locally for each account.
  Select the totals to see the breakdown by model. **Refresh accounts** rereads
  the local account list and usage.

  **Refresh quotas** checks all accounts with credentials, including disabled
  accounts and those hidden by filters. The list shows each provider's usage
  windows, remaining allowances and Codex credits as results arrive. Select a
  quota or **Status & quota** to see when it was checked, inspect reset times
  or retry one account. Opening Accounts alone makes no provider requests.

  **Add account** opens a dialog for device-code login or supported credential
  imports (paste, environment, file, and provider-specific sources). Device login
  shows progress and can be cancelled. Stored credentials stay out of the
  frontend. The form clears pasted credentials on submission.
  Account IDs are optional. When omitted, the app uses the provider username,
  upstream account ID, or provider name, adding a numeric suffix if needed.
  Explicit IDs must be unique.
  Changes preserve credential shards and concurrent token refreshes. If
  another editor changed account settings, refresh the list before retrying.
  A running gateway watches saved changes and reloads them automatically.
  Token refreshes are persisted before quota probes, including when quota fails.
  Quota checks are on demand and report unsupported/unavailable separately from zero.
- **Configuration** provides controls and section-level TOML for listeners,
  providers and service settings. Stored credentials stay in their original locations.

The inline policy editor, Routing and Configuration share a draft and saved-file
revision. **Validate** checks the combined draft.
**Save all changes** uses a locked, atomic write that preserves untouched sections.
If the file changes on disk, refresh can keep drafts for sections that are unchanged.
The running gateway picks up the saved file automatically. **Apply to gateway**
requests an immediate reload. The browser reports the file watcher’s status,
including changes that require a restart.

Investigate reads live daily databases first. After pruning, it can browse
Zstandard and XZ archives offline using private temporary SQLite snapshots.
Opening Investigate never creates or migrates a database. Its Lit components use
isolated styles and shared inspector queries. They load headers and bodies on
demand without running a separate inspector listener.

In the desktop app, use Command/Ctrl + 0 for Live, + 1 for Trends and + 2 for Investigate.
Shortcuts 3 through 6 open Gateway, Accounts, Routing and Configuration in order.
Shortcuts work when focus is outside an editor and no dialog is open.
The browser keeps its usual tab and zoom shortcuts.

Account drafts survive closing the panel, account selection and filtering.
The list marks each unsaved account. Press Escape or click the backdrop to return
to the list. Dismissal is disabled during account operations.

The app reads a single v2 `~/.tokn/router/config.toml` and the normal auth
store. Configure a fixed loopback API port. Use `tokn-gateway config init`
to initialize a new workspace or [convert an older file](../../README.md#upgrade-an-unversioned-file)
before opening it. The editor checks the primary file for concurrent changes.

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
removed. Open **Investigate** in either host. Shared query and editor tests run in
`cargo test --locked -p tokn-control`.
UI navigation discards cancelled native query results; a database read already
in progress finishes on a blocking worker rather than interrupting SQLite.

Use **Request context** in the toolbar to give the conversation more room.
Appearance is at the top of the Gateway, Accounts and Configuration panels.
System follows the operating system. Light and Dark override it. The preference
is saved locally and applies to every workspace.
