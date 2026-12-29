use crate::cli::config_context::{AccountView, ConfigContext, ResolvedProviderAuth};
use crate::cli::import::ImportArgs;
use crate::cli::login::LoginArgs;
use crate::config::{Account, AccountState, AccountTier};
use crate::util::timefmt::{relative_from_now, relative_from_now_ms};
use anyhow::{anyhow, bail, Result};
use clap::{Args, Subcommand};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;
use tokn_auth::AuthStore;

mod picker;

#[derive(Subcommand, Debug)]
pub enum AccountCmd {
  /// List configured accounts (grouped by provider, sorted by tier)
  List(ListArgs),
  /// Remove an account by id
  Remove { id: String },
  /// Show details for an account
  Show(ShowArgs),
  /// Add an account interactively (provider → credential source → id)
  Add(AddArgs),
  /// Log in to a provider and save the account
  Login(LoginArgs),
  /// Import an existing provider credential without prompting
  Import(ImportArgs),
  /// Force-refresh an account's short-lived access token (no-op for
  /// providers that use a static API key)
  Refresh { id: String },
  /// Show each account's saved tier, expiry, and optional quota on one line
  Status(StatusArgs),
  /// Choose active accounts interactively or by ID
  ///
  /// Run without a selection flag to open an inline checklist for one provider.
  /// Space toggles active and fallback. Tab opens advanced actions, including
  /// Only and Disable. Enter saves, Esc goes back, and Ctrl+C exits without saving.
  /// Activation is shared across profiles. Passthrough uses client credentials.
  #[command(after_help = "Examples
  tokn-gateway account switch
  tokn-gateway account switch --provider codex
  tokn-gateway account switch --only work
  tokn-gateway account switch --account work --account personal
  tokn-gateway account switch --all --provider codex")]
  Switch(SwitchArgs),
}

#[derive(Args, Debug)]
pub struct ListArgs {
  #[command(flatten)]
  pub view: AccountViewArgs,
  /// Only show accounts for this provider.
  #[arg(long, value_name = "ID")]
  pub provider: Option<String>,
  /// Skip live upstream quota lookups (faster, no network).
  #[arg(long)]
  pub no_quota: bool,
  /// Per-upstream timeout in seconds for the live quota probe.
  #[arg(long, default_value_t = 5u64)]
  pub timeout: u64,
}

#[derive(Args, Debug, Default)]
pub struct AccountViewArgs {
  /// Filter by a v2 account pool. Active/fallback state remains global.
  #[arg(long, value_name = "ID", conflicts_with = "profile")]
  pub pool: Option<String>,

  /// Filter through a profile's effective account selection. Read-only.
  #[arg(long, value_name = "ID", conflicts_with = "pool")]
  pub profile: Option<String>,
}

#[derive(Args, Debug)]
pub struct ShowArgs {
  pub id: String,

  #[command(flatten)]
  pub view: AccountViewArgs,
}

#[derive(Args, Debug)]
pub struct StatusArgs {
  pub id: Option<String>,

  #[command(flatten)]
  pub list: ListArgs,
}

#[derive(Args, Debug)]
pub struct AddArgs {
  /// Provider id (skip the provider picker).
  #[arg(long)]
  pub provider: Option<String>,
  /// Account id (skip the id prompt).
  #[arg(long)]
  pub id: Option<String>,
}

#[derive(Args, Debug, Default)]
pub struct SwitchArgs {
  /// Pick from this provider's accounts. Required for `--all`.
  #[arg(long, value_name = "ID")]
  pub provider: Option<String>,

  /// Make one account active and keep its enabled peers as fallback.
  #[arg(long, value_name = "ID")]
  pub only: Option<String>,

  /// Activate all enabled accounts for the specified provider.
  #[arg(long, requires = "provider", conflicts_with_all = ["only", "account_multi"])]
  pub all: bool,

  /// Repeat to activate a set of accounts together.
  #[arg(long = "account", value_name = "ID", conflicts_with_all = ["only", "all"])]
  pub account_multi: Vec<String>,

  /// Include disabled accounts in a scripted switch. The picker always shows them.
  #[arg(long)]
  pub include_disabled: bool,

  /// Reload the running gateway with the saved selection and configuration.
  #[cfg(unix)]
  #[arg(long)]
  pub reload: bool,
}

pub async fn run(cfg_path: Option<PathBuf>, cmd: AccountCmd) -> Result<()> {
  let context = ConfigContext::load(cfg_path.as_deref())?;
  let mut store = AuthStore::load(None, Some(context.path()))?;
  match cmd {
    AccountCmd::List(args) => list(&context, &mut store, args).await?,
    AccountCmd::Remove { id } => {
      let removed = store.remove(&id).ok_or_else(|| anyhow!("no account with id '{id}'"))?;
      store.save()?;
      tracing::info!(account = %removed.id, remaining = store.accounts.len(), "account removed");
      println!("Removed '{id}'");
    }
    AccountCmd::Show(args) => show(&context, &store, args)?,
    AccountCmd::Add(args) => add(&context, &mut store, args).await?,
    AccountCmd::Login(args) => crate::cli::login::run_with_context(&context, &mut store, args).await?,
    AccountCmd::Import(args) => crate::cli::import::run_with_context(&context, &mut store, args).await?,
    AccountCmd::Refresh { id } => refresh(&context, &mut store, &id).await?,
    AccountCmd::Status(args) => status(&context, &mut store, args).await?,
    AccountCmd::Switch(args) => switch(&mut store, args, context.path()).await?,
  }
  Ok(())
}

// ---------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------

async fn list(context: &ConfigContext, store: &mut AuthStore, args: ListArgs) -> Result<()> {
  let view = resolve_account_view(context, &args.view)?;
  let visible = account_indices(store, view.as_ref(), args.provider.as_deref());
  if visible.is_empty() {
    print_no_accounts(view.as_ref(), args.provider.as_deref());
    return Ok(());
  }

  let quotas = probe_accounts(
    context,
    store,
    &visible,
    args.no_quota,
    Duration::from_secs(args.timeout.max(1)),
  )
  .await?;

  // Render: group by provider (alphabetical), within each group sort by
  // effective state (Active → Fallback → Disabled). Account index in the
  // original Vec is preserved so we can pick the right quota slot.
  let mut by_provider: BTreeMap<String, Vec<usize>> = BTreeMap::new();
  for &i in &visible {
    let a = &store.accounts[i];
    by_provider.entry(a.provider.clone()).or_default().push(i);
  }
  print_account_view(view.as_ref());
  let mut first = true;
  for (provider, mut idxs) in by_provider {
    idxs.sort_by_key(|&i| state_sort_key(store.accounts[i].state()));
    if !first {
      println!();
    }
    first = false;
    println!("# {provider}");
    for i in idxs {
      render_account(&store.accounts[i], quotas.get(&i).expect("visible account was probed"));
    }
  }
  Ok(())
}

fn resolve_account_view(context: &ConfigContext, args: &AccountViewArgs) -> Result<Option<AccountView>> {
  context.resolve_account_view(args.pool.as_deref(), args.profile.as_deref())
}

fn account_indices(store: &AuthStore, view: Option<&AccountView>, provider: Option<&str>) -> Vec<usize> {
  store
    .accounts
    .iter()
    .enumerate()
    .filter(|(_, account)| provider.is_none_or(|id| account.provider == id))
    .filter_map(|(index, account)| view.is_none_or(|view| view.contains(account)).then_some(index))
    .collect()
}

fn print_account_view(view: Option<&AccountView>) {
  let Some(view) = view else {
    return;
  };
  println!("scope: {}", view.description());
  println!("activation: shared auth store");
  println!();
}

fn print_no_accounts(view: Option<&AccountView>, provider: Option<&str>) {
  match (view, provider) {
    (Some(view), Some(id)) => println!("(no accounts for '{id}' selected by {})", view.description()),
    (Some(view), None) => println!("(no accounts selected by {})", view.description()),
    (None, Some(id)) => println!("(no accounts for provider '{id}')"),
    (None, None) => println!("(no accounts) — run `tokn-gateway account add` to add one"),
  }
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
enum QuotaResult {
  Skipped,
  Ok {
    snap: tokn_auth::QuotaSnapshot,
    /// Completed exchange, including any rotated refresh token. Persisted
    /// even if the subsequent quota request fails.
    refreshed: Option<tokn_auth::RefreshOutcome>,
  },
  Err {
    message: String,
    refreshed: Option<tokn_auth::RefreshOutcome>,
  },
}

impl QuotaResult {
  fn refreshed(&self) -> Option<&tokn_auth::RefreshOutcome> {
    match self {
      Self::Skipped => None,
      Self::Ok { refreshed, .. } | Self::Err { refreshed, .. } => refreshed.as_ref(),
    }
  }
}

async fn probe_accounts(
  context: &ConfigContext,
  store: &mut AuthStore,
  indices: &[usize],
  skip: bool,
  timeout: Duration,
) -> Result<BTreeMap<usize, QuotaResult>> {
  let results = if skip {
    indices.iter().map(|_| QuotaResult::Skipped).collect()
  } else {
    // Fetch concurrently, with an outer timeout per account so one hung
    // upstream cannot freeze the command.
    let http = context.build_http_client(false)?;
    let futs = indices.iter().map(|&index| {
      let account = &store.accounts[index];
      fetch_quota(
        http.clone(),
        account.clone(),
        context.resolve_account_provider(account),
        timeout,
      )
    });
    futures::future::join_all(futs).await
  };
  let quotas: BTreeMap<usize, QuotaResult> = indices.iter().copied().zip(results).collect();

  persist_refreshed_accounts(store, &quotas)?;
  Ok(quotas)
}

fn persist_refreshed_accounts(store: &mut AuthStore, quotas: &BTreeMap<usize, QuotaResult>) -> Result<()> {
  let mut dirty = false;
  for (&index, quota) in quotas {
    if let Some(refreshed) = quota.refreshed() {
      dirty |= refreshed.apply_to(&mut store.accounts[index]);
    }
  }
  if dirty {
    store.save()?;
  }
  Ok(())
}

async fn fetch_quota(
  http: reqwest::Client,
  account: Account,
  provider: Result<ResolvedProviderAuth>,
  timeout: Duration,
) -> QuotaResult {
  let provider = match provider {
    Ok(provider) => provider,
    Err(error) => {
      return QuotaResult::Err {
        message: short_err(&error),
        refreshed: None,
      };
    }
  };
  let provider_auth = provider.auth();
  fetch_provider_quota(&http, provider.account_for_auth(&account), provider_auth, timeout).await
}

async fn fetch_provider_quota(
  http: &reqwest::Client,
  mut account: Account,
  provider_auth: &dyn tokn_auth::ProviderAuth,
  timeout: Duration,
) -> QuotaResult {
  // A quota request must see the access token and account id issued by
  // refresh. Keep the completed exchange outside the quota timeout so a
  // later failure cannot lose a rotated refresh token.
  let deadline = tokio::time::Instant::now() + timeout;
  let refresh =
    match tokio::time::timeout_at(deadline, provider_auth.refresh_credential_if_needed(http, &account)).await {
      Err(_) => {
        return QuotaResult::Err {
          message: "timeout".into(),
          refreshed: None,
        };
      }
      Ok(Err(error)) => {
        return QuotaResult::Err {
          message: short_err(&error),
          refreshed: None,
        };
      }
      Ok(Ok(refresh)) => refresh,
    };
  let refreshed = refresh.apply_to(&mut account).then_some(refresh);
  match tokio::time::timeout_at(deadline, provider_auth.probe_quota(http, &account)).await {
    Err(_) => QuotaResult::Err {
      message: "timeout".into(),
      refreshed,
    },
    Ok(Err(error)) => QuotaResult::Err {
      message: short_err(&error),
      refreshed,
    },
    Ok(Ok(snap)) => QuotaResult::Ok { snap, refreshed },
  }
}

fn short_err<E: std::fmt::Display>(e: &E) -> String {
  let s = e.to_string();
  if s.len() > 80 {
    format!("{}…", &s[..80])
  } else {
    s
  }
}

fn render_account(a: &Account, q: &QuotaResult) {
  println!("[{}] {}", state_marker(a.state()), a.id);

  let has = a.access_token.is_some() || a.api_key.is_some() || a.refresh_token.is_some();
  println!("  credentials : {}", if has { "present" } else { "missing" });

  // Expiry: short-lived OAuth (access_token_expires_at) vs static api_key.
  match a.access_token_expires_at {
    Some(ts) => println!("  expires     : {} (access_token)", relative_from_now(ts)),
    None if a.api_key.is_some() => println!("  expires     : never (static api_key)"),
    None => println!("  expires     : -"),
  }

  match q {
    QuotaResult::Skipped => {}
    QuotaResult::Err { message, .. } => println!("  quota       : unavailable ({message})"),
    QuotaResult::Ok { snap, .. } => render_snapshot(snap),
  }
}

fn render_snapshot(snap: &tokn_auth::QuotaSnapshot) {
  if let Some(plan) = &snap.plan {
    println!("  plan        : {plan}");
  }
  let reset = snap
    .reset_date
    .as_deref()
    .map(|d| format!(" — resets {d}"))
    .unwrap_or_default();
  if let Some(m) = &snap.metered {
    match m.entitlement {
      Some(0) => println!("  quota       : 0 / 0 {} (0.0%){reset}", m.label),
      Some(e) => {
        let pct = 100.0 * (m.remaining as f64) / (e as f64);
        println!("  quota       : {} / {e} {} ({pct:.1}%){reset}", m.remaining, m.label);
      }
      None => println!("  quota       : unlimited {}{reset}", m.label),
    }
  } else if !reset.is_empty() {
    println!("  quota       : monthly{reset}");
  }
  for b in &snap.secondary {
    print_usage_bucket(b);
  }
}

fn print_usage_bucket(b: &tokn_auth::UsageBucket) {
  let body = match (b.used, b.total, b.percent_used) {
    (Some(u), Some(t), Some(p)) => format!("{u} / {t} ({p:.1}%)"),
    (Some(u), Some(t), None) if t > 0 => {
      let p = 100.0 * (u as f64) / (t as f64);
      format!("{u} / {t} ({p:.1}%)")
    }
    (Some(u), Some(t), None) => format!("{u} / {t}"),
    (None, Some(t), Some(p)) => format!("{p:.1}% of {}", fmt_int(t)),
    (None, None, Some(p)) => format!("{p:.1}%"),
    (Some(u), None, _) => format!("{u} used"),
    _ => "-".to_string(),
  };
  let reset = b
    .reset_at_ms
    .map(|t| format!(" — resets {}", relative_from_now_ms(t)))
    .unwrap_or_default();
  println!("  {:<12}: {body}{reset}", b.label);
}

fn fmt_int(mut n: u64) -> String {
  // Thousands separator without pulling in num-format.
  if n == 0 {
    return "0".into();
  }
  let mut parts = Vec::new();
  while n > 0 {
    parts.push(format!("{:03}", n % 1000));
    n /= 1000;
  }
  let mut out = parts.pop().unwrap().trim_start_matches('0').to_string();
  if out.is_empty() {
    out.push('0');
  }
  while let Some(p) = parts.pop() {
    out.push(',');
    out.push_str(&p);
  }
  out
}

// ---------------------------------------------------------------------------
// show
// ---------------------------------------------------------------------------

fn show(context: &ConfigContext, store: &AuthStore, args: ShowArgs) -> Result<()> {
  let view = resolve_account_view(context, &args.view)?;
  let a = store
    .get(&args.id)
    .ok_or_else(|| anyhow!("no account with id '{}'", args.id))?;
  if let Some(view) = &view {
    if !view.contains(a) {
      bail!("account '{}' is not selected by {}", args.id, view.description());
    }
  }
  print_account_view(view.as_ref());
  println!("id: {}", a.id);
  println!("provider: {}", a.provider);
  println!("enabled: {}", a.enabled);
  println!("state: {}", state_label(a.state()));
  if !a.tags.is_empty() {
    println!("tags: {}", a.tags.join(", "));
  }
  if let Some(label) = &a.label {
    println!("label: {label}");
  }
  if let Some(refresh) = a.refresh_token.as_ref().map(|s| s.expose()) {
    println!("refresh_token: {}", mask(refresh));
  }
  if let Some(k) = a.api_key.as_ref().map(|s| s.expose()) {
    println!("api_key: {}", mask(k));
  }
  if a.access_token.is_some() || a.access_token_expires_at.is_some() {
    println!(
      "access_token: {}",
      a.access_token
        .as_ref()
        .map(|s| mask(s.expose()))
        .unwrap_or_else(|| "-".into())
    );
    match a.access_token_expires_at {
      Some(ts) => println!("access_token_expires_at: {ts} ({})", relative_from_now(ts)),
      None => println!("access_token_expires_at: -"),
    }
  }
  if let Some(b) = &a.base_url {
    println!("base_url: {b}");
  }
  if let Some(ts) = a.last_refresh {
    println!("last_refresh: {ts} ({})", relative_from_now(ts));
  }
  if !a.settings.is_empty() {
    println!("settings: {} keys", a.settings.len());
  }
  Ok(())
}

fn mask(s: &str) -> String {
  let n = s.len();
  if n <= 8 {
    return "***".into();
  }
  format!("{}…{}", &s[..4], &s[n - 4..])
}

// ---------------------------------------------------------------------------
// state / tier helpers
// ---------------------------------------------------------------------------

fn state_marker(s: AccountState) -> char {
  match s {
    AccountState::Active => 'A',
    AccountState::Fallback => 'F',
    AccountState::Disabled => 'D',
  }
}

fn state_sort_key(s: AccountState) -> u8 {
  match s {
    AccountState::Active => 0,
    AccountState::Fallback => 1,
    AccountState::Disabled => 2,
  }
}

fn state_label(s: AccountState) -> &'static str {
  match s {
    AccountState::Active => "active",
    AccountState::Fallback => "fallback",
    AccountState::Disabled => "disabled",
  }
}

// ---------------------------------------------------------------------------
// add (interactive wizard)
// ---------------------------------------------------------------------------

async fn add(context: &ConfigContext, store: &mut AuthStore, args: AddArgs) -> Result<()> {
  let provider_id = match args.provider {
    Some(provider) => provider,
    None => {
      let provider_ids = context.provider_ids();
      if provider_ids.is_empty() {
        bail!("the config has no enabled providers that support account credentials");
      }
      crate::cli::onboarding::pick_provider(&provider_ids)?
    }
  };
  let provider = context.resolve_provider(&provider_id)?;
  let client = context.build_http_client(false)?;
  let account = crate::cli::onboarding::interactive_add_account(&client, &provider, args.id).await?;
  let id = account.id.clone();
  let provider = account.provider.clone();
  store.upsert_in_main(account)?;
  store.save()?;
  tracing::info!(account = %id, %provider, path = %store.path().display(), "account added");
  println!("Saved account '{id}' ({provider}) to {}", store.path().display());
  Ok(())
}

// ---------------------------------------------------------------------------
// refresh (force OAuth token exchange)
// ---------------------------------------------------------------------------

async fn refresh(context: &ConfigContext, store: &mut AuthStore, id: &str) -> Result<()> {
  let account = store
    .get(id)
    .ok_or_else(|| anyhow!("no account with id '{id}'"))?
    .clone();

  let provider = context.resolve_account_provider(&account)?;
  let provider_auth = provider.auth();
  let auth_account = provider.account_for_auth(&account);
  let http = context.build_http_client(false)?;
  let outcome = provider_auth
    .refresh_credential(&http, &auth_account)
    .await
    .map_err(|e| anyhow!("refresh failed: {e}"))?;
  match &outcome {
    tokn_auth::RefreshOutcome::NotApplicable => {
      println!("nothing to refresh: account '{id}' uses a static credential");
      Ok(())
    }
    tokn_auth::RefreshOutcome::Unchanged => {
      println!("Credential for '{id}' is already current");
      Ok(())
    }
    tokn_auth::RefreshOutcome::Refreshed { expires_at, .. } => {
      let acct = store.get_mut(id).expect("checked above");
      outcome.apply_to(acct);
      store.save()?;
      tracing::info!(account = %id, "access token refreshed");
      println!(
        "Refreshed '{id}': access_token expires {}",
        relative_from_now(*expires_at)
      );
      Ok(())
    }
  }
}

// ---------------------------------------------------------------------------
// status (gh-auth-style one-line per account)
// ---------------------------------------------------------------------------

async fn status(context: &ConfigContext, store: &mut AuthStore, args: StatusArgs) -> Result<()> {
  let view = resolve_account_view(context, &args.list.view)?;
  let provider = args.list.provider.as_deref();
  let mut visible = account_indices(store, view.as_ref(), provider);
  if let Some(id) = &args.id {
    let account = store.get(id).ok_or_else(|| anyhow!("no account with id '{id}'"))?;
    if let Some(provider) = provider {
      if account.provider != provider {
        bail!("account '{id}' does not belong to provider '{provider}'");
      }
    }
    if let Some(view) = &view {
      if !view.contains(account) {
        bail!("account '{id}' is not selected by {}", view.description());
      }
    }
    visible.retain(|&index| store.accounts[index].id == *id);
  }
  if visible.is_empty() {
    print_no_accounts(view.as_ref(), provider);
    return Ok(());
  }
  let quotas = probe_accounts(
    context,
    store,
    &visible,
    args.list.no_quota,
    Duration::from_secs(args.list.timeout.max(1)),
  )
  .await?;

  print_account_view(view.as_ref());
  for index in visible {
    print_status_line(
      &store.accounts[index],
      quotas.get(&index).expect("visible account was probed"),
    );
  }
  Ok(())
}

fn print_status_line(a: &Account, q: &QuotaResult) {
  let state = state_label(a.state());
  let expiry = match a.access_token_expires_at {
    Some(ts) => relative_from_now(ts),
    None if a.api_key.is_some() => "static".into(),
    None => "-".into(),
  };
  let extra = quota_status_summary(q);
  let extra = if extra.is_empty() {
    String::new()
  } else {
    format!(" · {extra}")
  };
  println!("{} ({}) [{state}] · expires {expiry}{extra}", a.id, a.provider);
}

fn quota_status_summary(quota: &QuotaResult) -> String {
  match quota {
    QuotaResult::Ok { snap, .. } => snap
      .plan
      .iter()
      .chain(snap.headline.iter())
      .map(String::as_str)
      .filter(|value| !value.trim().is_empty())
      .collect::<Vec<_>>()
      .join(" · "),
    QuotaResult::Err { message, .. } => format!("quota: {message}"),
    QuotaResult::Skipped => String::new(),
  }
}

// ---------------------------------------------------------------------------
// switch (tri-state activation)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct SwitchChange {
  id: String,
  provider: String,
  old: AccountState,
  new: AccountState,
}

async fn switch(store: &mut AuthStore, mut args: SwitchArgs, _config: &std::path::Path) -> Result<()> {
  let changes = if args.only.is_none() && !args.all && args.account_multi.is_empty() {
    let Some(changes) = picker::choose(&mut store.accounts, &mut args, _config).await? else {
      eprintln!("Cancelled. No changes saved.");
      return Ok(());
    };
    changes
  } else {
    apply_switch(&mut store.accounts, &args)?
  };
  if changes.is_empty() {
    println!("no changes");
  } else {
    store.save()?;
    for c in &changes {
      println!(
        "{}  ({})  {} → {}",
        c.id,
        c.provider,
        state_label(c.old),
        state_label(c.new)
      );
    }
    tracing::debug!(changes = changes.len(), "account switch saved");
  }
  #[cfg(unix)]
  if args.reload {
    use anyhow::Context;
    return crate::cli::lifecycle::reload(Some(_config))
      .await
      .context("Account selection is saved on disk, but gateway reload was not confirmed");
  } else if !changes.is_empty() {
    eprintln!("Saved. Run `tokn-gateway reload` with the same configuration to update a running gateway.");
  }
  #[cfg(not(unix))]
  if !changes.is_empty() {
    eprintln!("Saved. Restart a running gateway to apply the new selection.");
  }
  Ok(())
}

/// Pure mutation kernel for `switch`. Extracted for unit-testing.
fn apply_switch(accounts: &mut [Account], args: &SwitchArgs) -> Result<Vec<SwitchChange>> {
  // Validate exactly one mode is set.
  let modes_set = (args.only.is_some() as u8) + (args.all as u8) + (!args.account_multi.is_empty() as u8);
  if modes_set == 0 {
    bail!("choose an account with --only <ID>, --all --provider <ID>, or repeated --account <ID>");
  }
  if modes_set > 1 {
    bail!("`--only`, `--all`, and `--account` are mutually exclusive");
  }

  // Resolve the set of target ids and the affected provider scope.
  let mut providers = std::collections::BTreeSet::new();
  let active_ids: std::collections::BTreeSet<_> = args.only.iter().chain(&args.account_multi).collect();
  if args.all {
    let provider = args
      .provider
      .as_ref()
      .ok_or_else(|| anyhow!("--all requires --provider"))?;
    if !accounts.iter().any(|a| &a.provider == provider) {
      bail!("no accounts for provider '{provider}'");
    }
    providers.insert(provider.clone());
  }
  for id in &active_ids {
    let provider = lookup_provider(accounts, id)?;
    if let Some(scope) = &args.provider {
      if provider != *scope {
        bail!("account '{id}' does not belong to provider '{scope}'");
      }
    }
    providers.insert(provider);
  }

  let mut changes = Vec::new();
  for a in accounts.iter_mut() {
    let selected = active_ids.contains(&a.id);
    if !providers.contains(&a.provider) || (!a.enabled && !selected && !args.include_disabled) {
      continue;
    }
    let state = if args.all || selected {
      AccountState::Active
    } else {
      AccountState::Fallback
    };
    changes.extend(set_state(a, state));
  }
  Ok(changes)
}

fn set_state(account: &mut Account, new: AccountState) -> Option<SwitchChange> {
  let old = account.state();
  if old == new {
    return None;
  }
  account.enabled = new != AccountState::Disabled;
  match new {
    AccountState::Active => account.tier = AccountTier::Active,
    AccountState::Fallback => account.tier = AccountTier::Fallback,
    AccountState::Disabled => {}
  }
  Some(SwitchChange {
    id: account.id.clone(),
    provider: account.provider.clone(),
    old,
    new,
  })
}

fn lookup_provider(accounts: &[Account], id: &str) -> Result<String> {
  accounts
    .iter()
    .find(|a| a.id == id)
    .map(|a| a.provider.clone())
    .ok_or_else(|| anyhow!("no account with id '{id}'"))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::util::secret::Secret;
  use clap::Parser;
  use tokn_core::account::AccountTier;

  #[derive(Clone, Copy)]
  enum QuotaBehavior {
    Success,
    Failure,
    Timeout,
  }

  struct RefreshingAuth(QuotaBehavior);

  #[test]
  fn compact_status_includes_plan_and_usage_headline() {
    let quota = QuotaResult::Ok {
      snap: tokn_auth::QuotaSnapshot {
        plan: Some("plus".into()),
        headline: Some("5h: 23% used, weekly: 41% used".into()),
        ..Default::default()
      },
      refreshed: None,
    };
    assert_eq!(quota_status_summary(&quota), "plus · 5h: 23% used, weekly: 41% used");
    let quota = QuotaResult::Ok {
      snap: tokn_auth::QuotaSnapshot {
        headline: Some("5h: 23% used".into()),
        ..Default::default()
      },
      refreshed: None,
    };
    assert_eq!(quota_status_summary(&quota), "5h: 23% used");
    assert!(quota_status_summary(&QuotaResult::Skipped).is_empty());
  }

  #[async_trait::async_trait]
  impl tokn_auth::ProviderAuth for RefreshingAuth {
    fn id(&self) -> &'static str {
      "codex"
    }

    async fn refresh_credential(
      &self,
      _client: &reqwest::Client,
      _account: &Account,
    ) -> tokn_auth::Result<tokn_auth::RefreshOutcome> {
      panic!("quota probes must use conditional refresh");
    }

    async fn refresh_credential_if_needed(
      &self,
      _client: &reqwest::Client,
      _account: &Account,
    ) -> tokn_auth::Result<tokn_auth::RefreshOutcome> {
      Ok(tokn_auth::RefreshOutcome::Refreshed {
        access_token: "new-access".into(),
        expires_at: 200,
        refresh_token: Some("new-refresh".into()),
        id_token: Some("new-id".into()),
        username: Some("new-user".into()),
        provider_account_id: Some("new-account".into()),
      })
    }

    async fn verify_credential(
      &self,
      _client: &reqwest::Client,
      _account: &Account,
    ) -> tokn_auth::Result<tokn_auth::VerifyOutcome> {
      panic!("quota probes do not need another credential verification");
    }

    async fn probe_quota(
      &self,
      _client: &reqwest::Client,
      account: &Account,
    ) -> tokn_auth::Result<tokn_auth::QuotaSnapshot> {
      assert_eq!(account.access_token.as_ref().unwrap().expose(), "new-access");
      assert_eq!(account.refresh_token.as_ref().unwrap().expose(), "new-refresh");
      assert_eq!(account.provider_account_id.as_deref(), Some("new-account"));
      match self.0 {
        QuotaBehavior::Success => Ok(tokn_auth::QuotaSnapshot::default()),
        QuotaBehavior::Failure => Err(tokn_auth::AuthError::Upstream("quota failed".into())),
        QuotaBehavior::Timeout => std::future::pending().await,
      }
    }
  }

  #[tokio::test]
  async fn quota_probes_use_and_persist_rotated_credentials_even_when_quota_fails() {
    for behavior in [QuotaBehavior::Success, QuotaBehavior::Failure, QuotaBehavior::Timeout] {
      let directory = tempfile::tempdir().unwrap();
      let auth_path = directory.path().join("auth.yaml");
      let mut store = AuthStore::load(Some(&auth_path), None).unwrap();
      let mut account = acct("primary", "codex", true, AccountTier::Active);
      account.access_token = Some(Secret::new("old-access".into()));
      account.refresh_token = Some(Secret::new("old-refresh".into()));
      store.upsert_in_main(account.clone()).unwrap();
      let result = fetch_provider_quota(
        &reqwest::Client::new(),
        account,
        &RefreshingAuth(behavior),
        Duration::from_millis(100),
      )
      .await;

      match behavior {
        QuotaBehavior::Success => assert!(matches!(&result, QuotaResult::Ok { .. })),
        QuotaBehavior::Failure => {
          assert!(matches!(&result, QuotaResult::Err { message, .. } if message.contains("quota failed")));
        }
        QuotaBehavior::Timeout => {
          assert!(matches!(&result, QuotaResult::Err { message, .. } if message == "timeout"));
        }
      }
      persist_refreshed_accounts(&mut store, &BTreeMap::from([(0, result)])).unwrap();
      let saved = AuthStore::load(Some(&auth_path), None).unwrap();
      let account = saved.get("primary").unwrap();
      assert_eq!(account.access_token.as_ref().unwrap().expose(), "new-access");
      assert_eq!(account.refresh_token.as_ref().unwrap().expose(), "new-refresh");
      assert_eq!(account.id_token.as_ref().unwrap().expose(), "new-id");
      assert_eq!(account.access_token_expires_at, Some(200));
      assert_eq!(account.username.as_deref(), Some("new-user"));
      assert_eq!(account.provider_account_id.as_deref(), Some("new-account"));
    }
  }

  fn write_v2_openai_config(path: &std::path::Path) {
    std::fs::write(
      path,
      r#"
schema_version = 2

[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"

[profiles.coding]
route = "managed"
binding = { path = "/v1" }

[profiles.coding.account_pool]
accounts = ["primary"]

[routes.managed]
kind = "managed"
providers = ["company-openai"]
provider = { kind = "any" }
model = { kind = "capability" }
operation = "preserve"

[providers.company-openai]
driver = "openai"
base_url = "https://llm.example.test/v1"
"#,
    )
    .unwrap();
  }

  #[test]
  fn fmt_int_groups_thousands() {
    assert_eq!(fmt_int(0), "0");
    assert_eq!(fmt_int(7), "7");
    assert_eq!(fmt_int(999), "999");
    assert_eq!(fmt_int(1_000), "1,000");
    assert_eq!(fmt_int(80_000_000), "80,000,000");
    assert_eq!(fmt_int(6_000_000), "6,000,000");
  }

  #[test]
  fn read_only_account_views_accept_pool_or_profile() {
    let cli =
      crate::cli::Cli::try_parse_from(["tokn-router", "account", "list", "--pool", "primary", "--no-quota"]).unwrap();
    let crate::cli::Cmd::Account(AccountCmd::List(args)) = cli.cmd else {
      panic!("expected account list");
    };
    assert_eq!(args.view.pool.as_deref(), Some("primary"));
    assert_eq!(args.view.profile, None);

    let cli =
      crate::cli::Cli::try_parse_from(["tokn-router", "account", "show", "primary", "--profile", "coding"]).unwrap();
    let crate::cli::Cmd::Account(AccountCmd::Show(args)) = cli.cmd else {
      panic!("expected account show");
    };
    assert_eq!(args.id, "primary");
    assert_eq!(args.view.profile.as_deref(), Some("coding"));

    assert!(crate::cli::Cli::try_parse_from([
      "tokn-router",
      "account",
      "status",
      "--pool",
      "primary",
      "--profile",
      "coding",
    ])
    .is_err());
    assert!(
      crate::cli::Cli::try_parse_from(["tokn-router", "account", "switch", "--pool", "primary", "--only", "a"])
        .is_err()
    );
  }

  #[tokio::test]
  async fn v2_account_views_filter_list_and_show() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.toml");
    write_v2_openai_config(&config_path);
    let context = ConfigContext::load(Some(&config_path)).unwrap();
    let auth_path = directory.path().join("auth.yaml");
    let mut store = AuthStore::load(Some(&auth_path), None).unwrap();
    store.accounts.extend([
      acct("primary", "company-openai", true, AccountTier::Active),
      acct("secondary", "company-openai", true, AccountTier::Fallback),
    ]);

    list(
      &context,
      &mut store,
      ListArgs {
        provider: None,
        view: AccountViewArgs {
          pool: Some("profile.coding".into()),
          profile: None,
        },
        no_quota: true,
        timeout: 1,
      },
    )
    .await
    .unwrap();
    show(
      &context,
      &store,
      ShowArgs {
        id: "primary".into(),
        view: AccountViewArgs {
          pool: None,
          profile: Some("coding".into()),
        },
      },
    )
    .unwrap();
    assert!(show(
      &context,
      &store,
      ShowArgs {
        id: "secondary".into(),
        view: AccountViewArgs {
          pool: Some("profile.coding".into()),
          profile: None,
        },
      },
    )
    .is_err());
  }

  fn acct(id: &str, provider: &str, enabled: bool, tier: AccountTier) -> Account {
    Account {
      id: id.into(),
      provider: provider.into(),
      enabled,
      tier,
      label: None,
      tags: vec![],
      base_url: None,
      headers: std::collections::BTreeMap::new(),
      auth_type: None,
      username: None,
      api_key: None,
      api_key_expires_at: None,
      access_token: None,
      access_token_expires_at: None,
      id_token: None,
      refresh_token: None,
      provider_account_id: None,
      extra: std::collections::BTreeMap::new(),
      refresh_url: None,
      last_refresh: None,
      settings: toml::Table::new(),
    }
  }

  fn switch_args(
    only: Option<&str>,
    all: bool,
    provider: Option<&str>,
    accts: &[&str],
    include_disabled: bool,
  ) -> SwitchArgs {
    SwitchArgs {
      only: only.map(String::from),
      all,
      provider: provider.map(String::from),
      account_multi: accts.iter().map(|s| s.to_string()).collect(),
      include_disabled,
      #[cfg(unix)]
      reload: false,
    }
  }

  #[test]
  fn switch_only_promotes_named_demotes_others_in_same_provider() {
    let mut accts = vec![
      acct("a1", "p1", true, AccountTier::Active),
      acct("a2", "p1", true, AccountTier::Active),
      acct("b1", "p2", true, AccountTier::Active), // untouched (different provider)
    ];
    let changes = apply_switch(&mut accts, &switch_args(Some("a2"), false, None, &[], false)).unwrap();
    // a1: Active→Fallback; a2: already Active→no change; b1: untouched.
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].id, "a1");
    assert_eq!(changes[0].new, AccountState::Fallback);
    assert_eq!(accts[0].tier, AccountTier::Fallback);
    assert_eq!(accts[1].tier, AccountTier::Active);
    assert_eq!(accts[2].tier, AccountTier::Active);
  }

  #[test]
  fn switch_all_marks_every_enabled_account_in_provider_active() {
    let mut accts = vec![
      acct("a1", "p1", true, AccountTier::Fallback),
      acct("a2", "p1", true, AccountTier::Fallback),
      acct("a3", "p1", false, AccountTier::Fallback), // disabled, skipped
    ];
    let changes = apply_switch(&mut accts, &switch_args(None, true, Some("p1"), &[], false)).unwrap();
    assert_eq!(changes.len(), 2);
    assert!(accts[0].tier == AccountTier::Active);
    assert!(accts[1].tier == AccountTier::Active);
    assert!(!accts[2].enabled); // unchanged
  }

  #[test]
  fn switch_account_repeatable_promotes_listed_demotes_rest() {
    let mut accts = vec![
      acct("a1", "p1", true, AccountTier::Active),
      acct("a2", "p1", true, AccountTier::Active),
      acct("a3", "p1", true, AccountTier::Fallback),
    ];
    apply_switch(&mut accts, &switch_args(None, false, None, &["a1", "a3"], false)).unwrap();
    assert_eq!(accts[0].tier, AccountTier::Active);
    assert_eq!(accts[1].tier, AccountTier::Fallback);
    assert_eq!(accts[2].tier, AccountTier::Active);
  }

  #[test]
  fn switch_rejects_zero_or_multiple_modes() {
    let mut accts = vec![acct("a1", "p1", true, AccountTier::Active)];
    assert!(apply_switch(&mut accts, &switch_args(None, false, None, &[], false)).is_err());
    assert!(apply_switch(&mut accts, &switch_args(Some("a1"), true, Some("p1"), &[], false)).is_err());
  }

  #[test]
  fn switch_unknown_id_errors() {
    let mut accts = vec![acct("a1", "p1", true, AccountTier::Active)];
    assert!(apply_switch(&mut accts, &switch_args(Some("ghost"), false, None, &[], false)).is_err());
  }

  #[tokio::test]
  async fn v2_list_status_and_refresh_resolve_configured_provider() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.toml");
    write_v2_openai_config(&config_path);
    let context = ConfigContext::load(Some(&config_path)).unwrap();
    let auth_path = directory.path().join("auth.yaml");
    let mut store = AuthStore::load(Some(&auth_path), None).unwrap();
    let mut account = acct("primary", "company-openai", true, AccountTier::Active);
    account.api_key = Some(Secret::new("sk-test".into()));
    store.accounts.push(account);

    list(
      &context,
      &mut store,
      ListArgs {
        provider: None,
        view: AccountViewArgs::default(),
        no_quota: true,
        timeout: 1,
      },
    )
    .await
    .unwrap();
    status(
      &context,
      &mut store,
      StatusArgs {
        id: Some("primary".into()),
        list: ListArgs {
          provider: Some("company-openai".into()),
          view: AccountViewArgs::default(),
          no_quota: false,
          timeout: 5,
        },
      },
    )
    .await
    .unwrap();
    refresh(&context, &mut store, "primary").await.unwrap();

    let client = context.build_http_client(true).unwrap();
    let failed = fetch_quota(
      client,
      store.accounts[0].clone(),
      Err(anyhow!("provider resolution failed")),
      Duration::from_secs(1),
    )
    .await;
    assert!(matches!(failed, QuotaResult::Err { message, .. } if message == "provider resolution failed"));
  }

  #[tokio::test]
  async fn empty_account_views_return_without_network_access() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.toml");
    write_v2_openai_config(&config_path);
    let context = ConfigContext::load(Some(&config_path)).unwrap();
    let auth_path = directory.path().join("auth.yaml");
    let mut store = AuthStore::load(Some(&auth_path), None).unwrap();

    list(
      &context,
      &mut store,
      ListArgs {
        provider: None,
        view: AccountViewArgs::default(),
        no_quota: false,
        timeout: 1,
      },
    )
    .await
    .unwrap();
    status(
      &context,
      &mut store,
      StatusArgs {
        id: None,
        list: ListArgs {
          provider: None,
          view: AccountViewArgs {
            pool: Some("profile.coding".into()),
            profile: None,
          },
          no_quota: false,
          timeout: 5,
        },
      },
    )
    .await
    .unwrap();
  }
}
