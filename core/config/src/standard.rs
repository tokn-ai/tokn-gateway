use crate::model_score_pattern_error;
use crate::{error, file_identity, paths, v2};

pub use error::{Error, GuardedEditError, GuardedEditResult, Result};
pub use file_identity::FileIdentity;
pub use tokn_core::account::{Account, AccountConfig, AccountState, AccountTier, AuthType};
pub use tokn_core::AgentId;

use serde::{Deserialize, Serialize};
use snafu::ResultExt;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokn_core::provider::ID_GITHUB_COPILOT;

pub const DEFAULT_PORT: u16 = 4141;
pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PROXY_PORT: u16 = 4142;
pub const DEFAULT_PROVIDER: &str = ID_GITHUB_COPILOT;
use crate::DEFAULT_SESSION_TTL_SECS;

#[derive(Clone, Copy)]
enum ConfigEditPreimage<'a> {
  Missing,
  Contents(&'a [u8]),
}

impl<'a> ConfigEditPreimage<'a> {
  fn from_expected(expected: Option<&'a [u8]>) -> Self {
    match expected {
      Some(contents) => Self::Contents(contents),
      None => Self::Missing,
    }
  }

  fn matches(self, current: Option<&[u8]>) -> bool {
    match self {
      Self::Missing => current.is_none(),
      Self::Contents(expected) => current == Some(expected),
    }
  }
}

/// An exclusive advisory lock for one config file.
///
/// The lock is represented by a persistent, same-directory lock file. Dropping
/// this guard releases the operating-system lock but deliberately leaves that
/// file in place so concurrent processes always lock the same inode.
#[derive(Debug)]
#[must_use = "dropping the config lock immediately releases it"]
pub struct ConfigFileLock {
  path: PathBuf,
  requested_path: PathBuf,
  file: File,
}

impl ConfigFileLock {
  /// The config file protected by this guard, with its parent directory
  /// canonicalized so lexical aliases share one lock.
  pub fn path(&self) -> &Path {
    &self.path
  }

  /// Atomically replace arbitrary config contents under this already-held
  /// lock when the target still has the expected exact preimage.
  ///
  /// `None` requires the target to remain missing. `Some(bytes)` requires it
  /// to be present with those exact bytes. The target itself must not be a
  /// symbolic link. That condition is checked before the initial read and
  /// again immediately before the final preimage check and atomic replace.
  pub fn replace_contents_if_unchanged(&self, expected: Option<&[u8]>, contents: &[u8]) -> GuardedEditResult<()> {
    replace_contents_if_unchanged_locked(&self.path, &self.requested_path, expected, contents)
  }
}

impl Drop for ConfigFileLock {
  fn drop(&mut self) {
    let _ = self.file.unlock();
  }
}

/// Try to acquire the exclusive advisory writer lock for `path`.
///
/// This call never waits for another writer. It creates the target directory
/// and a persistent same-directory lock file when needed, then returns
/// [`Error::ConfigLocked`] when another cooperating process holds the lock.
pub fn lock_config_file(path: &Path) -> Result<ConfigFileLock> {
  ensure_config_parent(path)?;
  let requested_path = path;
  let path = canonical_config_path(path)?;
  let lock_path = config_lock_path(&path)?;
  reject_config_lock_symlink(requested_path, &lock_path)?;
  let mut options = OpenOptions::new();
  options.read(true).write(true).create(true);
  #[cfg(unix)]
  {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
  }
  let file = options.open(&lock_path).map_err(|source| Error::ConfigLock {
    path: requested_path.to_path_buf(),
    lock_path: lock_path.clone(),
    source,
  })?;
  validate_open_config_lock(requested_path, &lock_path, &file)?;
  match file.try_lock() {
    Ok(()) => {
      validate_open_config_lock(requested_path, &lock_path, &file)?;
      Ok(ConfigFileLock {
        path,
        requested_path: requested_path.to_path_buf(),
        file,
      })
    }
    Err(std::fs::TryLockError::WouldBlock) => Err(Error::ConfigLocked {
      path: requested_path.to_path_buf(),
      lock_path,
    }),
    Err(std::fs::TryLockError::Error(source)) => Err(Error::ConfigLock {
      path: requested_path.to_path_buf(),
      lock_path,
      source,
    }),
  }
}

fn config_parent(path: &Path) -> &Path {
  path
    .parent()
    .filter(|parent| !parent.as_os_str().is_empty())
    .unwrap_or_else(|| Path::new("."))
}

fn canonical_config_path(path: &Path) -> Result<PathBuf> {
  let file_name = path.file_name().ok_or_else(|| Error::InvalidConfigLockPath {
    path: path.to_path_buf(),
  })?;
  let parent = config_parent(path);
  let canonical_parent = std::fs::canonicalize(parent).map_err(|source| Error::ResolveConfigDirectory {
    path: path.to_path_buf(),
    parent: parent.to_path_buf(),
    source,
  })?;
  Ok(canonical_parent.join(file_name))
}

fn config_lock_path(path: &Path) -> Result<PathBuf> {
  let file_name = path.file_name().ok_or_else(|| Error::InvalidConfigLockPath {
    path: path.to_path_buf(),
  })?;
  let mut lock_name = OsString::from(".");
  lock_name.push(file_name);
  lock_name.push(".lock");
  Ok(path.with_file_name(lock_name))
}

fn reject_config_lock_symlink(path: &Path, lock_path: &Path) -> Result<()> {
  match std::fs::symlink_metadata(lock_path) {
    Ok(metadata) if metadata.file_type().is_symlink() => Err(Error::ConfigLockSymlink {
      path: path.to_path_buf(),
      lock_path: lock_path.to_path_buf(),
    }),
    Ok(metadata) if !metadata.is_file() => Err(invalid_config_lock_file(path, lock_path, "must be a regular file")),
    Ok(_) => Ok(()),
    Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(source) => Err(Error::ConfigLock {
      path: path.to_path_buf(),
      lock_path: lock_path.to_path_buf(),
      source,
    }),
  }
}

fn validate_open_config_lock(path: &Path, lock_path: &Path, file: &File) -> Result<()> {
  match std::fs::symlink_metadata(lock_path) {
    Ok(metadata) if metadata.file_type().is_symlink() => {
      return Err(Error::ConfigLockSymlink {
        path: path.to_path_buf(),
        lock_path: lock_path.to_path_buf(),
      });
    }
    Ok(metadata) if !metadata.is_file() => {
      return Err(invalid_config_lock_file(path, lock_path, "must be a regular file"));
    }
    Ok(_) => {}
    Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
      return Err(Error::ConfigLockChanged {
        path: path.to_path_buf(),
        lock_path: lock_path.to_path_buf(),
      });
    }
    Err(source) => {
      return Err(Error::ConfigLock {
        path: path.to_path_buf(),
        lock_path: lock_path.to_path_buf(),
        source,
      });
    }
  };

  let opened_identity = FileIdentity::from_file(file).map_err(|source| Error::ConfigLock {
    path: path.to_path_buf(),
    lock_path: lock_path.to_path_buf(),
    source,
  })?;
  let linked_identity = FileIdentity::from_path(lock_path).map_err(|source| Error::ConfigLock {
    path: path.to_path_buf(),
    lock_path: lock_path.to_path_buf(),
    source,
  })?;
  if opened_identity != linked_identity {
    return Err(Error::ConfigLockChanged {
      path: path.to_path_buf(),
      lock_path: lock_path.to_path_buf(),
    });
  }

  Ok(())
}

fn invalid_config_lock_file(path: &Path, lock_path: &Path, reason: &str) -> Error {
  Error::ConfigLock {
    path: path.to_path_buf(),
    lock_path: lock_path.to_path_buf(),
    source: std::io::Error::new(
      std::io::ErrorKind::InvalidInput,
      format!("config lock `{}` {reason}", lock_path.display()),
    ),
  }
}

/// Atomically replace arbitrary config contents when the target still has the
/// expected exact preimage.
///
/// `None` requires the target to remain missing. `Some(bytes)` requires it to
/// be present with those exact bytes. This function does not parse or validate
/// either preimage or replacement contents.
///
/// A missing target is installed with create-if-absent semantics, so a file
/// that appears while the replacement is being staged is never overwritten.
/// The target must not be a symbolic link. This function serializes project
/// config writers with [`lock_config_file`], but a non-cooperating external
/// editor can still race the final check-and-rename window for an existing
/// target because portable filesystems do not offer content-based
/// compare-and-swap.
pub fn replace_contents_if_unchanged(path: &Path, expected: Option<&[u8]>, contents: &[u8]) -> GuardedEditResult<()> {
  let lock = lock_config_file(path)?;
  lock.replace_contents_if_unchanged(expected, contents)
}

fn replace_contents_if_unchanged_locked(
  path: &Path,
  error_path: &Path,
  expected: Option<&[u8]>,
  contents: &[u8],
) -> GuardedEditResult<()> {
  reject_config_symlink(path, error_path)?;
  let expected = ConfigEditPreimage::from_expected(expected);
  let current = read_optional_config_bytes(path)?;
  if !expected.matches(current.as_deref()) {
    return Err(GuardedEditError::Changed {
      path: error_path.to_path_buf(),
    });
  }

  ensure_config_parent(path)?;
  let staged = stage_atomic_contents(path, contents)?;
  commit_staged_atomic_write_guarded(path, error_path, staged, expected)
}

/// In-memory settings for the programmatic router and account pool APIs.
/// File-backed applications use [v2::CompiledConfig].
#[derive(Debug, Clone, Default)]
pub struct Config {
  pub api_key: ApiKeyConfig,
  pub server: ServerConfig,
  pub pool: PoolConfig,
  pub db: DbConfig,
  pub proxy: ProxyConfig,
  pub proxy_mode: ProxyModeConfig,
  pub logging: LoggingConfig,
  pub defaults: DefaultsConfig,
  pub agents: BTreeMap<String, AgentConfig>,
  pub profiles: BTreeMap<String, ProfileConfig>,
  pub model_families: Vec<ModelFamily>,
  /// Sparse provider scores keyed by an exact model ID or trailing-`*` prefix.
  /// Higher scores are preferred; providers omitted from all matching rules
  /// retain the neutral score zero.
  pub model_scores: BTreeMap<String, BTreeMap<String, i32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ApiKeyConfig {
  /// Require client API keys for gateway-managed API and intercepted proxy requests.
  /// Passthrough traffic always preserves client credentials and bypasses this check.
  #[serde(default)]
  pub enabled: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RouteMode {
  Passthrough,
  Switch,
  Exact,
  #[default]
  Route,
  Fuzzy,
}

impl RouteMode {
  /// Whether requests preserve the selected upstream provider and model.
  pub const fn is_verbatim(self) -> bool {
    matches!(self, Self::Passthrough | Self::Switch)
  }
}

/// Where an agent binding obtains its accounts.
///
/// `Agent` preserves the original migration behavior: discover and import the
/// linked agent's credentials. `Main` keeps the agent credentials untouched
/// and uses the gateway's existing default account pool instead.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentAccountSource {
  #[default]
  Agent,
  Main,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProviderMode {
  Passthrough,
  Switch,
}

impl ProxyProviderMode {
  pub fn as_route_mode(self) -> RouteMode {
    match self {
      Self::Passthrough => RouteMode::Passthrough,
      Self::Switch => RouteMode::Switch,
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelFamily {
  pub name: String,
  #[serde(default)]
  pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DefaultsConfig {
  #[serde(default)]
  pub mode: RouteMode,
  #[serde(default)]
  pub agent_id: Option<AgentId>,
  #[serde(default)]
  pub default_provider_id: Option<String>,
  #[serde(default)]
  pub providers: Option<Vec<String>>,
  #[serde(default)]
  pub accounts: Option<Vec<String>>,
  #[serde(default)]
  pub model_families: Vec<ModelFamily>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProfileConfig {
  #[serde(default)]
  pub mode: Option<RouteMode>,
  #[serde(default)]
  pub agent_id: Option<AgentId>,
  #[serde(default)]
  pub default_provider_id: Option<String>,
  #[serde(default)]
  pub providers: Option<Vec<String>>,
  #[serde(default)]
  pub accounts: Option<Vec<String>>,
  #[serde(default)]
  pub model_families: Option<Vec<ModelFamily>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AgentConfig {
  #[serde(default)]
  pub mode: Option<RouteMode>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub profile: Option<String>,
  #[serde(default, skip_serializing_if = "is_agent_account_source")]
  pub account_source: AgentAccountSource,
  /// Desired provider for a main-account `switch` or `passthrough` binding.
  ///
  /// The generated profile's `default_provider_id` is only the runtime
  /// materialization of this value.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub provider: Option<String>,
  /// Optional canonical gateway-provider filter used when this binding reads
  /// from the main account pool. Omitted means every effective provider.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub provider_filter: Option<Vec<String>>,
  /// Legacy agent-side provider namespaces redirected by this binding.
  ///
  /// This is retained for migration only. Unlike `provider_filter`, these
  /// values do not identify providers in the gateway's main account pool.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub source_providers: Option<Vec<String>>,
  #[serde(default, skip_serializing_if = "is_false")]
  pub sync: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
  #[serde(default = "default_host")]
  pub host: String,
  #[serde(default = "default_port")]
  pub port: u16,
  #[serde(default)]
  pub route_mode: RouteMode,
  #[serde(default)]
  pub cors: CorsConfig,
}

impl Default for ServerConfig {
  fn default() -> Self {
    Self {
      host: default_host(),
      port: default_port(),
      route_mode: RouteMode::default(),
      cors: CorsConfig::default(),
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CorsConfig {
  #[serde(default)]
  pub enabled: bool,
  #[serde(default)]
  pub allow_localhost: bool,
  #[serde(default)]
  pub allowed_origins: Vec<String>,
}

impl CorsConfig {
  pub fn validate(&self) -> Result<()> {
    if self.enabled && !self.allow_localhost && self.allowed_origins.is_empty() {
      return error::CorsOriginsEmptySnafu.fail();
    }
    self.canonical_allowed_origins().map(|_| ())
  }

  pub fn canonical_allowed_origins(&self) -> Result<BTreeSet<String>> {
    self
      .allowed_origins
      .iter()
      .map(|origin| canonical_cors_origin(origin))
      .collect()
  }
}

fn canonical_cors_origin(origin: &str) -> Result<String> {
  let parsed = reqwest::Url::parse(origin).map_err(|error| Error::InvalidCorsOrigin {
    origin: origin.to_string(),
    message: error.to_string(),
  })?;
  if !matches!(parsed.scheme(), "http" | "https") {
    return Err(Error::InvalidCorsOrigin {
      origin: origin.to_string(),
      message: "scheme must be http or https".into(),
    });
  }
  if parsed.host().is_none()
    || !parsed.username().is_empty()
    || parsed.password().is_some()
    || parsed.path() != "/"
    || parsed.query().is_some()
    || parsed.fragment().is_some()
  {
    return Err(Error::InvalidCorsOrigin {
      origin: origin.to_string(),
      message: "expected only scheme, host, and optional port".into(),
    });
  }
  Ok(parsed.origin().ascii_serialization())
}

fn default_host() -> String {
  DEFAULT_HOST.to_string()
}

fn default_port() -> u16 {
  DEFAULT_PORT
}

fn default_proxy_port() -> u16 {
  DEFAULT_PROXY_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolConfig {
  #[serde(default = "default_strategy")]
  pub strategy: String,
  #[serde(default = "default_cooldown")]
  pub failure_cooldown_secs: u64,
  /// How long a session id stays bound to its chosen account.
  /// Sliding window: refreshed on every successful use.
  #[serde(default = "default_session_ttl")]
  pub session_ttl_secs: u64,
  /// Configure how long to retain a session entry from its last successful use
  /// for debug/observability before eventually forgetting it.
  /// The effective retained TTL is clamped to at least `session_ttl_secs`.
  /// Set to `0` to retain entries exactly for the affinity TTL.
  #[serde(default = "default_session_tombstone")]
  pub session_tombstone_secs: u64,
}

impl Default for PoolConfig {
  fn default() -> Self {
    Self {
      strategy: default_strategy(),
      failure_cooldown_secs: default_cooldown(),
      session_ttl_secs: default_session_ttl(),
      session_tombstone_secs: default_session_tombstone(),
    }
  }
}

fn default_strategy() -> String {
  "round_robin".into()
}

fn default_cooldown() -> u64 {
  60
}

fn default_session_ttl() -> u64 {
  DEFAULT_SESSION_TTL_SECS
}

fn default_session_tombstone() -> u64 {
  0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbConfig {
  #[serde(default = "default_true")]
  pub enabled: bool,
  #[serde(default, alias = "db_path")]
  pub usage_db_path: Option<PathBuf>,
  #[serde(default)]
  pub sessions_db_path: Option<PathBuf>,
  #[serde(default)]
  pub requests_dir: Option<PathBuf>,
  #[serde(default = "default_true")]
  pub record_sessions: bool,
  #[serde(default = "default_true")]
  pub record_request_bodies: bool,
  /// Maximum stored body size in bytes (default: 10 MiB). Larger bodies are omitted entirely.
  #[serde(default = "default_body_max_bytes")]
  pub body_max_bytes: usize,
  /// Maximum live body delta chain depth. Zero keeps exact deduplication and disables deltas.
  #[serde(default = "crate::default_body_delta_depth")]
  pub body_delta_depth: u8,
  /// Number of previous requests in the same session to consider as delta bases.
  #[serde(default = "crate::default_body_delta_window")]
  pub body_delta_window: u8,
  #[serde(default = "default_write_queue_capacity")]
  pub write_queue_capacity: usize,
  #[serde(default)]
  pub archive_extension: Option<String>,
}

impl Default for DbConfig {
  fn default() -> Self {
    Self {
      enabled: true,
      usage_db_path: None,
      sessions_db_path: None,
      requests_dir: None,
      record_sessions: true,
      record_request_bodies: true,
      body_max_bytes: default_body_max_bytes(),
      body_delta_depth: crate::default_body_delta_depth(),
      body_delta_window: crate::default_body_delta_window(),
      write_queue_capacity: default_write_queue_capacity(),
      archive_extension: None,
    }
  }
}

impl DbConfig {
  fn validate(&self) -> Result<()> {
    if let Some((field, message)) = crate::body_delta_settings_error(self.body_delta_depth, self.body_delta_window) {
      return Err(Error::Other {
        message: format!("[db].{field} {message}"),
      });
    }
    Ok(())
  }

  pub fn resolve_paths(&self) -> Result<tokn_core::db::DbPaths> {
    Ok(tokn_core::db::DbPaths {
      usage_db: self
        .usage_db_path
        .clone()
        .map(Ok)
        .unwrap_or_else(paths::default_usage_db)?,
      sessions_db: self
        .sessions_db_path
        .clone()
        .map(Ok)
        .unwrap_or_else(paths::default_sessions_db)?,
      requests_dir: self
        .requests_dir
        .clone()
        .map(Ok)
        .unwrap_or_else(paths::default_requests_dir)?,
    })
  }
}

fn default_true() -> bool {
  true
}

fn is_false(value: &bool) -> bool {
  !*value
}

fn is_agent_account_source(value: &AgentAccountSource) -> bool {
  *value == AgentAccountSource::Agent
}

fn default_body_max_bytes() -> usize {
  10 * 1024 * 1024
}

fn default_write_queue_capacity() -> usize {
  4096
}

/// Outbound HTTP/HTTPS/SOCKS proxy configuration.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProxyConfig {
  #[serde(default)]
  pub url: Option<String>,
  #[serde(default)]
  pub no_proxy: Vec<String>,
  #[serde(default)]
  pub system: bool,
}

impl ProxyConfig {
  pub fn validate(&self) -> Result<()> {
    if let Some(u) = &self.url {
      let parsed = reqwest::Url::parse(u).map_err(|e| Error::ProxyUrl { message: e.to_string() })?;
      match parsed.scheme() {
        "http" | "https" | "socks5" | "socks5h" => {}
        other => {
          return error::ProxySchemeSnafu {
            scheme: other.to_string(),
          }
          .fail()
        }
      }
    }
    Ok(())
  }

  pub fn to_http_options(&self) -> tokn_core::util::http::HttpClientOptions {
    tokn_core::util::http::HttpClientOptions {
      url: self.url.clone(),
      no_proxy: self.no_proxy.clone(),
      system: self.system,
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyModeConfig {
  #[serde(default = "default_host")]
  pub host: String,
  #[serde(default = "default_proxy_port")]
  pub port: u16,
  #[serde(default)]
  pub route_mode: RouteMode,
  #[serde(default)]
  pub ca_dir: Option<PathBuf>,
  #[serde(default)]
  pub intercept_hosts: Vec<String>,
  #[serde(default)]
  pub passthrough_hosts: Vec<String>,
  #[serde(default)]
  pub provider_modes: BTreeMap<String, ProxyProviderMode>,
}

impl Default for ProxyModeConfig {
  fn default() -> Self {
    Self {
      host: default_host(),
      port: default_proxy_port(),
      route_mode: RouteMode::default(),
      ca_dir: None,
      intercept_hosts: Vec::new(),
      passthrough_hosts: Vec::new(),
      provider_modes: BTreeMap::new(),
    }
  }
}

impl ProxyModeConfig {
  pub fn validate(&self) -> Result<()> {
    for host in &self.intercept_hosts {
      if !is_proxy_host(host) {
        return error::ProxyInterceptHostSnafu { host: host.clone() }.fail();
      }
    }
    for host in &self.passthrough_hosts {
      if !is_proxy_host(host) {
        return error::ProxyPassthroughHostSnafu { host: host.clone() }.fail();
      }
    }
    Ok(())
  }

  pub fn resolved_ca_dir(&self) -> Result<PathBuf> {
    self.ca_dir.clone().map(Ok).unwrap_or_else(paths::default_ca_dir)
  }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LoggingConfig {
  #[serde(default = "default_log_level")]
  pub level: String,
  #[serde(default)]
  pub format: LogFormat,
  #[serde(default)]
  pub target: LogTarget,
  #[serde(default)]
  pub dir: Option<PathBuf>,
  #[serde(default = "default_true")]
  pub ansi: bool,
  #[serde(default)]
  pub include_spans: bool,
}

impl Default for LoggingConfig {
  fn default() -> Self {
    Self {
      level: default_log_level(),
      format: LogFormat::default(),
      target: LogTarget::default(),
      dir: None,
      ansi: true,
      include_spans: false,
    }
  }
}

fn default_log_level() -> String {
  "info,tokn_router=info".into()
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LogFormat {
  Pretty,
  #[default]
  Compact,
  Json,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LogTarget {
  Stderr,
  File,
  #[default]
  Both,
}

impl AgentConfig {
  pub fn validate(&self, name: &str) -> Result<()> {
    validate_profile_name(name)?;
    if let Some(profile) = self.profile.as_deref() {
      validate_profile_name(profile)?;
    }
    validate_provider_id(&format!("agents.{name}.provider"), self.provider.as_deref())?;
    validate_providers(
      &format!("agents.{name}.provider_filter"),
      self.provider_filter.as_deref(),
    )?;
    validate_providers(
      &format!("agents.{name}.source_providers"),
      self.source_providers.as_deref(),
    )?;
    if self.provider.is_some() {
      let mode = self.mode.unwrap_or(RouteMode::Route);
      if self.account_source != AgentAccountSource::Main || !mode.is_verbatim() {
        return error::InvalidAccountSnafu {
          id: format!("agents.{name}.provider"),
          message: String::from(
            "provider is only valid with account_source = \"main\" and mode = \"passthrough\" or \"switch\"",
          ),
        }
        .fail();
      }
      if self.provider_filter.is_some() {
        return error::InvalidAccountSnafu {
          id: format!("agents.{name}.provider"),
          message: String::from("provider and provider_filter are mutually exclusive"),
        }
        .fail();
      }
    }
    if self.provider_filter.is_some()
      && (self.account_source != AgentAccountSource::Main || self.mode.unwrap_or(RouteMode::Route).is_verbatim())
    {
      return error::InvalidAccountSnafu {
        id: format!("agents.{name}.provider_filter"),
        message: String::from(
          "provider_filter is only valid with account_source = \"main\" and mode = \"route\", \"fuzzy\", or \"exact\"",
        ),
      }
      .fail();
    }
    Ok(())
  }
}

impl Config {
  pub fn validate(&self) -> Result<()> {
    self.server.cors.validate()?;
    self.proxy.validate()?;
    self.proxy_mode.validate()?;
    self.db.validate()?;
    self.validate_execution_defaults()?;
    for (name, agent) in &self.agents {
      agent.validate(name)?;
    }
    for (name, profile) in &self.profiles {
      validate_profile_name(name)?;
      validate_execution_profile(name, profile)?;
    }
    Ok(())
  }

  fn validate_execution_defaults(&self) -> Result<()> {
    validate_model_families(&self.model_families)?;
    validate_model_scores(&self.model_scores)?;
    validate_model_families(&self.defaults.model_families)?;
    validate_provider_id(
      "defaults.default_provider_id",
      self.defaults.default_provider_id.as_deref(),
    )?;
    validate_providers("defaults.providers", self.defaults.providers.as_deref())?;
    validate_account_ids("defaults.accounts", self.defaults.accounts.as_deref())?;
    Ok(())
  }
}

/// Edit, validate, and atomically write a config file guarded by an exact
/// preimage, returning the exact serialized contents passed to the writer.
///
/// `None` requires the file to remain missing. `Some(bytes)` requires the
/// file to be present with those exact bytes. The preimage is checked before
/// the edit closure is invoked and again after the replacement is staged.
///
/// A missing preimage is installed with create-if-absent semantics. For an
/// existing file, this method serializes project config writers, but a
/// non-cooperating external editor can still race the final
/// check-and-rename window because portable filesystems do not offer
/// content-based compare-and-swap.
pub fn edit_primary_if_unchanged<F>(path: &Path, expected: Option<&[u8]>, f: F) -> GuardedEditResult<String>
where
  F: FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
{
  let lock = lock_config_file(path)?;
  let locked_path = lock.path();
  let expected = ConfigEditPreimage::from_expected(expected);
  let current = read_optional_config_bytes(locked_path)?;
  if !expected.matches(current.as_deref()) {
    return Err(GuardedEditError::Changed {
      path: path.to_path_buf(),
    });
  }
  let raw = match current {
    Some(contents) => String::from_utf8(contents).map_err(|source| Error::Read {
      path: path.to_path_buf(),
      source: std::io::Error::new(std::io::ErrorKind::InvalidData, source),
    })?,
    None => String::new(),
  };
  let serialised = serialise_document_edit(path, &raw, matches!(expected, ConfigEditPreimage::Missing), f)?;
  ensure_config_parent(locked_path)?;
  write_atomic_guarded_locked(locked_path, path, &serialised, expected)?;
  Ok(serialised)
}

/// Require the native v2 schema marker before reading or modifying an editable document.
pub fn validate_edit_schema(document: &toml_edit::DocumentMut, path: &Path) -> Result<()> {
  v2::validate_marker(document.get("schema_version"), toml_edit::Item::as_integer, path)?;
  Ok(())
}

/// Validate the source marker before editing, then compile the complete replacement before writing.
pub fn edit_primary_in_place<F>(path: &Path, f: F) -> Result<()>
where
  F: FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
{
  let lock = lock_config_file(path)?;
  let raw = std::fs::read_to_string(lock.path()).context(error::ReadSnafu { path: path.to_owned() })?;
  let contents = serialise_document_edit(path, &raw, false, f)?;
  write_config_contents_locked(lock.path(), &contents)
}

fn serialise_document_edit<F>(path: &Path, raw: &str, creating: bool, f: F) -> Result<String>
where
  F: FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
{
  let mut document: toml_edit::DocumentMut = raw.parse().context(error::ParseEditSnafu { path: path.to_owned() })?;
  if !creating {
    validate_edit_schema(&document, path)?;
  }
  f(&mut document)?;
  let contents = document.to_string();
  v2::parse_config(&contents, path)?;
  Ok(contents)
}

/// Compile the explicit gateway file or the default config.toml.
pub fn load_config(explicit: Option<&Path>) -> Result<v2::CompiledConfig> {
  Ok(v2::load_config(&resolve_config_path(explicit)?)?)
}

fn ensure_config_parent(path: &Path) -> Result<()> {
  if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
    std::fs::create_dir_all(parent).context(error::CreateDirSnafu {
      path: parent.to_path_buf(),
    })?;
  }
  Ok(())
}

fn write_config_contents_locked(path: &Path, contents: &str) -> Result<()> {
  ensure_config_parent(path)?;
  write_atomic_locked(path, contents)
}

fn read_optional_config_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
  match std::fs::read(path) {
    Ok(contents) => Ok(Some(contents)),
    Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
    Err(source) => Err(Error::Read {
      path: path.to_path_buf(),
      source,
    }),
  }
}

pub fn resolve_config_path(explicit: Option<&Path>) -> Result<PathBuf> {
  match explicit {
    Some(path) => Ok(path.to_path_buf()),
    None => paths::config_path(),
  }
}

fn validate_execution_profile(name: &str, profile: &ProfileConfig) -> Result<()> {
  if let Some(model_families) = profile.model_families.as_deref() {
    validate_model_families(model_families)?;
  }
  validate_provider_id(
    &format!("profiles.{name}.default_provider_id"),
    profile.default_provider_id.as_deref(),
  )?;
  validate_providers(&format!("profiles.{name}.providers"), profile.providers.as_deref())?;
  validate_account_ids(&format!("profiles.{name}.accounts"), profile.accounts.as_deref())?;
  Ok(())
}

fn validate_model_families(families: &[ModelFamily]) -> Result<()> {
  for family in families {
    if family.name.trim().is_empty() {
      return error::InvalidAccountSnafu {
        id: String::from("model_families"),
        message: String::from("model family name must be non-empty"),
      }
      .fail();
    }
    if family.members.is_empty() {
      return error::InvalidAccountSnafu {
        id: family.name.clone(),
        message: String::from("model family must have at least one member"),
      }
      .fail();
    }
    if family.members.iter().any(|member| member.trim().is_empty()) {
      return error::InvalidAccountSnafu {
        id: family.name.clone(),
        message: String::from("model family members must be non-empty"),
      }
      .fail();
    }
  }
  Ok(())
}

fn validate_profile_name(name: &str) -> Result<()> {
  if name.trim().is_empty() || name.contains('/') {
    return error::InvalidAccountSnafu {
      id: name.to_string(),
      message: String::from("profile name must be non-empty and must not contain '/'"),
    }
    .fail();
  }
  Ok(())
}

fn validate_providers(section: &str, providers: Option<&[String]>) -> Result<()> {
  validate_ids(section, providers, "provider ids must be non-empty")
}

fn validate_model_scores(scores: &BTreeMap<String, BTreeMap<String, i32>>) -> Result<()> {
  for (model, providers) in scores {
    if let Some(message) = model_score_pattern_error(model) {
      return error::InvalidAccountSnafu {
        id: format!("model_scores.{model}"),
        message: String::from(message),
      }
      .fail();
    }
    if providers.is_empty() {
      return error::InvalidAccountSnafu {
        id: format!("model_scores.{model}"),
        message: String::from("provider score maps must not be empty"),
      }
      .fail();
    }
    for provider in providers.keys() {
      if provider.trim().is_empty() || provider.trim() != provider {
        return error::InvalidAccountSnafu {
          id: format!("model_scores.{model}.{provider}"),
          message: String::from("provider ids must be non-empty and have no surrounding whitespace"),
        }
        .fail();
      }
    }
  }
  Ok(())
}

fn validate_provider_id(section: &str, provider_id: Option<&str>) -> Result<()> {
  if matches!(provider_id, Some(id) if id.trim().is_empty()) {
    return error::InvalidAccountSnafu {
      id: section.to_string(),
      message: "provider id must be non-empty".to_string(),
    }
    .fail();
  }
  Ok(())
}

fn validate_account_ids(section: &str, ids: Option<&[String]>) -> Result<()> {
  validate_ids(section, ids, "account ids must be non-empty")
}

fn validate_ids(section: &str, ids: Option<&[String]>, message: &str) -> Result<()> {
  let Some(ids) = ids else {
    return Ok(());
  };
  for id in ids {
    if id.trim().is_empty() {
      return error::InvalidAccountSnafu {
        id: section.to_string(),
        message: message.to_string(),
      }
      .fail();
    }
  }
  Ok(())
}

#[allow(dead_code)]
fn is_token(s: &str) -> bool {
  !s.is_empty()
    && s.bytes().all(|b| {
      matches!(b,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+'
            | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z')
    })
}

fn is_proxy_host(s: &str) -> bool {
  let trimmed = s.trim();
  !trimmed.is_empty()
    && trimmed
      .bytes()
      .all(|b| matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*'))
}

fn write_atomic_locked(path: &Path, contents: &str) -> Result<()> {
  let staged = stage_atomic_write(path, contents)?;
  let from = staged.path().to_path_buf();
  staged.persist(path).map(|_| ()).map_err(|error| Error::Rename {
    from,
    to: path.to_path_buf(),
    source: error.error,
  })
}

fn write_atomic_guarded_locked(
  path: &Path,
  error_path: &Path,
  contents: &str,
  expected: ConfigEditPreimage<'_>,
) -> GuardedEditResult<()> {
  let staged = stage_atomic_write(path, contents)?;
  commit_staged_atomic_write_guarded(path, error_path, staged, expected)
}

fn commit_staged_atomic_write_guarded(
  path: &Path,
  error_path: &Path,
  staged: tempfile::NamedTempFile,
  expected: ConfigEditPreimage<'_>,
) -> GuardedEditResult<()> {
  reject_config_symlink(path, error_path)?;
  let current = read_optional_config_bytes(path)?;
  if !expected.matches(current.as_deref()) {
    return Err(GuardedEditError::Changed {
      path: error_path.to_path_buf(),
    });
  }

  let from = staged.path().to_path_buf();
  match expected {
    ConfigEditPreimage::Missing => match staged.persist_noclobber(path) {
      Ok(_) => Ok(()),
      Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Err(GuardedEditError::Changed {
        path: error_path.to_path_buf(),
      }),
      Err(error) => Err(
        Error::Write {
          path: path.to_path_buf(),
          source: error.error,
        }
        .into(),
      ),
    },
    ConfigEditPreimage::Contents(_) => {
      staged.persist(path).map_err(|error| Error::Rename {
        from,
        to: path.to_path_buf(),
        source: error.error,
      })?;
      Ok(())
    }
  }
}

fn reject_config_symlink(path: &Path, error_path: &Path) -> Result<()> {
  match std::fs::symlink_metadata(path) {
    Ok(metadata) if metadata.file_type().is_symlink() => Err(Error::ConfigSymlink {
      path: error_path.to_path_buf(),
    }),
    Ok(_) => Ok(()),
    Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(source) => Err(Error::Read {
      path: path.to_path_buf(),
      source,
    }),
  }
}

fn stage_atomic_write(path: &Path, contents: &str) -> Result<tempfile::NamedTempFile> {
  stage_atomic_contents(path, contents.as_bytes())
}

fn stage_atomic_contents(path: &Path, contents: &[u8]) -> Result<tempfile::NamedTempFile> {
  let parent = path
    .parent()
    .filter(|parent| !parent.as_os_str().is_empty())
    .unwrap_or_else(|| Path::new("."));
  let mut staged = tempfile::Builder::new()
    .prefix(".tokn-config-")
    .suffix(".tmp")
    .tempfile_in(parent)
    .context(error::WriteSnafu {
      path: path.to_path_buf(),
    })?;
  staged.as_file_mut().write_all(contents).context(error::WriteSnafu {
    path: staged.path().to_path_buf(),
  })?;
  staged.as_file().sync_all().context(error::WriteSnafu {
    path: staged.path().to_path_buf(),
  })?;
  Ok(staged)
}

#[cfg(test)]
mod tests {
  use super::*;
  const V2_DOC: &str = "# preserved comment\nschema_version = 2\n[listeners.api]\nkind = 'llm_api'\nbind = '127.0.0.1:4141'\nclient_auth = 'none'\n";

  fn set_bind(doc: &mut toml_edit::DocumentMut) {
    if doc.is_empty() {
      *doc = V2_DOC.parse().unwrap();
    }
    doc["listeners"]["api"]["bind"] = toml_edit::value("127.0.0.1:5151");
  }

  #[test]
  fn invalid_proxy_url_errors_do_not_echo_credentials() {
    let proxy = ProxyConfig {
      url: Some("http://user:sentinel-password@[".into()),
      ..Default::default()
    };

    let error = proxy.validate().unwrap_err();

    assert!(!error.to_string().contains("sentinel-password"));
  }

  #[test]
  fn default_paths_use_tokn_router_home() {
    let home = tokn_core::util::paths::router_home().expect("home directory should resolve");

    assert_eq!(paths::config_dir().unwrap(), home);
    assert_eq!(paths::config_path().unwrap(), home.join("config.toml"));
    assert_eq!(paths::data_dir().unwrap(), home);
    assert_eq!(paths::cache_dir().unwrap(), home.join("cache"));
    assert_eq!(paths::default_usage_db().unwrap(), home.join("usage.db"));
    assert_eq!(paths::default_sessions_db().unwrap(), home.join("sessions.db"));
    assert_eq!(paths::default_requests_dir().unwrap(), home.join("requests"));
    assert_eq!(paths::default_logs_dir().unwrap(), home.join("logs"));
    assert_eq!(paths::default_ca_dir().unwrap(), home.join("ca"));
  }

  #[test]
  fn schema_aware_editor_updates_and_validates_v2_documents() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    let contents = r#"# keep this comment
schema_version = 2

[service.request_limits]
max_wire_bytes = 1024
max_decoded_bytes = 2048

[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
"#;
    std::fs::write(&path, contents).unwrap();

    edit_primary_in_place(&path, |document| {
      document["service"]["request_limits"]["max_wire_bytes"] = toml_edit::value(4096);
      Ok(())
    })
    .unwrap();

    let updated = std::fs::read_to_string(&path).unwrap();
    assert!(updated.starts_with("# keep this comment\n"));
    assert!(updated.contains("max_wire_bytes = 4096"));
    let compiled = v2::load_config(&path).unwrap();
    assert_eq!(compiled.service().request_limits().max_wire_bytes(), 4096);
  }

  #[test]
  fn schema_aware_editor_rejects_invalid_v2_post_images() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    let contents = r#"schema_version = 2

[service.request_limits]
max_wire_bytes = 1024
max_decoded_bytes = 2048

[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
"#;
    std::fs::write(&path, contents).unwrap();

    let error = edit_primary_in_place(&path, |document| {
      document["service"]["request_limits"]["max_wire_bytes"] = toml_edit::value(0);
      Ok(())
    })
    .unwrap_err();

    assert!(error.to_string().contains("max_wire_bytes"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
  }

  #[test]
  fn schema_aware_editor_refuses_implicit_schema_conversion() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    let contents = "schema_version = 2\n";
    std::fs::write(&path, contents).unwrap();

    let error = edit_primary_in_place(&path, |document| {
      document.remove("schema_version");
      Ok(())
    })
    .unwrap_err();

    assert!(error.to_string().contains("schema_version = 2"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
  }

  #[test]
  fn schema_aware_editor_rejects_invalid_schema_markers_before_editing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");

    for original in [
      "",
      "[server]",
      "schema_version = '2'",
      "schema_version = 1",
      "schema_version = 3",
    ] {
      std::fs::write(&path, original).unwrap();
      assert!(edit_primary_in_place(&path, |_| panic!("invalid input reached editor")).is_err());
      assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }
  }

  #[test]
  fn replace_contents_replaces_exact_existing_bytes_without_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = b"\xfflegacy contents\0";
    let replacement = b"\0generated v2 contents\xfe";
    std::fs::write(&path, initial).unwrap();

    replace_contents_if_unchanged(&path, Some(initial), replacement).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), replacement);
  }

  #[test]
  fn config_file_lock_reports_contention_and_can_be_reacquired_after_drop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let first = lock_config_file(&path).unwrap();

    let error = lock_config_file(&path).unwrap_err();

    assert!(matches!(error, Error::ConfigLocked { path: locked, .. } if locked == path));
    let lock_path = config_lock_path(first.path()).unwrap();
    assert_eq!(lock_path.parent(), first.path().parent());

    drop(first);
    assert!(lock_path.is_file());
    let _reacquired = lock_config_file(&path).unwrap();
  }

  #[test]
  fn config_file_lock_normalizes_parent_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("nested");
    std::fs::create_dir(&parent).unwrap();
    let path = parent.join("config.toml");
    let alias = parent.join("../nested/config.toml");
    let first = lock_config_file(&path).unwrap();

    let error = lock_config_file(&alias).unwrap_err();

    assert_eq!(first.path(), canonical_config_path(&path).unwrap());
    assert!(matches!(error, Error::ConfigLocked { path: locked, .. } if locked == alias));
  }

  #[cfg(unix)]
  #[test]
  fn config_file_lock_rejects_a_preexisting_lock_symlink() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let lock_path = config_lock_path(&canonical_config_path(&path).unwrap()).unwrap();
    let victim = dir.path().join("victim.lock");
    std::fs::write(&victim, "do not use as a lock").unwrap();
    symlink(&victim, &lock_path).unwrap();

    let error = lock_config_file(&path).unwrap_err();

    assert!(matches!(
      error,
      Error::ConfigLockSymlink {
        path: rejected,
        lock_path: rejected_lock,
      } if rejected == path && rejected_lock == lock_path
    ));
    assert!(std::fs::symlink_metadata(&lock_path).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "do not use as a lock");
  }

  #[test]
  fn held_config_file_lock_can_replace_a_snapshotted_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = b"legacy contents";
    let replacement = b"generated v2 contents";
    std::fs::write(&path, initial).unwrap();
    let lock = lock_config_file(&path).unwrap();
    let snapshot = std::fs::read(lock.path()).unwrap();

    lock
      .replace_contents_if_unchanged(Some(&snapshot), replacement)
      .unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), replacement);
    let error = replace_contents_if_unchanged(&path, Some(replacement), b"recursive writer").unwrap_err();
    assert!(matches!(error, GuardedEditError::Config(Error::ConfigLocked { path: locked, .. }) if locked == path));
  }

  #[test]
  fn existing_config_writers_share_the_public_file_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let lock = lock_config_file(&path).unwrap();

    let edit_error = edit_primary_in_place(&path, |_| Ok(())).unwrap_err();
    assert!(matches!(edit_error, Error::ConfigLocked { path: locked, .. } if locked == path));

    drop(lock);
    std::fs::write(&path, V2_DOC).unwrap();
    edit_primary_in_place(&path, |_| Ok(())).unwrap();
  }

  #[cfg(unix)]
  #[test]
  fn replace_contents_rejects_a_symlink_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let victim = dir.path().join("victim.toml");
    let initial = b"victim contents";
    std::fs::write(&victim, initial).unwrap();
    symlink(&victim, &path).unwrap();

    let error = replace_contents_if_unchanged(&path, Some(initial), b"replacement").unwrap_err();

    assert!(matches!(
      error,
      GuardedEditError::Config(Error::ConfigSymlink { path: rejected }) if rejected == path
    ));
    assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&victim).unwrap(), initial);
  }

  #[test]
  fn replace_contents_rejects_changed_bytes_and_preserves_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let current = b"current contents";
    std::fs::write(&path, current).unwrap();

    let error = replace_contents_if_unchanged(&path, Some(b"stale contents"), b"replacement").unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert_eq!(std::fs::read(&path).unwrap(), current);
  }

  #[test]
  fn replace_contents_creates_a_missing_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/config.toml");
    let replacement = b"\xffgenerated contents\0";

    replace_contents_if_unchanged(&path, None, replacement).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), replacement);
  }

  #[test]
  fn guarded_edit_rejects_changed_present_contents_before_invoking_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let current = b"[server]\nport = 5151\n";
    std::fs::write(&path, current).unwrap();
    let invoked = std::cell::Cell::new(false);

    let error = edit_primary_if_unchanged(&path, Some(b"[server]\nport = 4141\n"), |_| {
      invoked.set(true);
      Ok(())
    })
    .unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert!(!invoked.get());
    assert_eq!(std::fs::read(&path).unwrap(), current);
  }

  #[test]
  fn guarded_edit_rejects_file_created_after_missing_preimage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let created = b"[server]\nport = 5151\n";
    std::fs::write(&path, created).unwrap();
    let invoked = std::cell::Cell::new(false);

    let error = edit_primary_if_unchanged(&path, None, |_| {
      invoked.set(true);
      Ok(())
    })
    .unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert!(!invoked.get());
    assert_eq!(std::fs::read(&path).unwrap(), created);
  }

  #[test]
  fn guarded_edit_rechecks_the_preimage_after_invoking_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = V2_DOC.as_bytes();
    let concurrent = b"[server]\nport = 6262\n";
    std::fs::write(&path, initial).unwrap();

    let error = edit_primary_if_unchanged(&path, Some(initial), |doc| {
      set_bind(doc);
      std::fs::write(&path, concurrent).unwrap();
      Ok(())
    })
    .unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert_eq!(std::fs::read(&path).unwrap(), concurrent);
  }

  #[test]
  fn guarded_commit_rechecks_after_staging_without_overwriting_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = V2_DOC.as_bytes();
    let concurrent = b"[server]\nport = 6262\n";
    std::fs::write(&path, initial).unwrap();
    let staged = stage_atomic_write(&path, "[server]\nport = 5151\n").unwrap();
    let staged_path = staged.path().to_path_buf();
    std::fs::write(&path, concurrent).unwrap();

    let error =
      commit_staged_atomic_write_guarded(&path, &path, staged, ConfigEditPreimage::Contents(initial)).unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert_eq!(std::fs::read(&path).unwrap(), concurrent);
    assert!(!staged_path.exists());
  }

  #[test]
  fn guarded_staged_writes_use_distinct_paths_and_reject_stale_preimages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = V2_DOC.as_bytes();
    let first = b"[server]\nport = 5151\n";
    let second = b"[server]\nport = 6262\n";
    std::fs::write(&path, initial).unwrap();
    let first_staged = stage_atomic_write(&path, std::str::from_utf8(first).unwrap()).unwrap();
    let second_staged = stage_atomic_write(&path, std::str::from_utf8(second).unwrap()).unwrap();
    let first_staged_path = first_staged.path().to_path_buf();
    let second_staged_path = second_staged.path().to_path_buf();

    assert_ne!(first_staged_path, second_staged_path);
    commit_staged_atomic_write_guarded(&path, &path, first_staged, ConfigEditPreimage::Contents(initial)).unwrap();
    let error = commit_staged_atomic_write_guarded(&path, &path, second_staged, ConfigEditPreimage::Contents(initial))
      .unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert_eq!(std::fs::read(&path).unwrap(), first);
    assert!(!first_staged_path.exists());
    assert!(!second_staged_path.exists());
  }

  #[test]
  fn replace_contents_rejects_a_target_created_after_staging() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let concurrent = b"concurrent contents";
    let staged = stage_atomic_contents(&path, b"replacement contents").unwrap();
    let staged_path = staged.path().to_path_buf();
    std::fs::write(&path, concurrent).unwrap();

    let error = commit_staged_atomic_write_guarded(&path, &path, staged, ConfigEditPreimage::Missing).unwrap_err();

    assert!(matches!(error, GuardedEditError::Changed { path: changed } if changed == path));
    assert_eq!(std::fs::read(&path).unwrap(), concurrent);
    assert!(!staged_path.exists());
  }

  #[test]
  fn guarded_edit_does_not_reuse_the_legacy_predictable_staging_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let legacy_staging_path = path.with_extension("toml.tmp");
    std::fs::write(&legacy_staging_path, "sentinel").unwrap();

    edit_primary_if_unchanged(&path, None, |doc| {
      set_bind(doc);
      Ok(())
    })
    .unwrap();

    assert_eq!(std::fs::read_to_string(&legacy_staging_path).unwrap(), "sentinel");
    assert!(std::fs::read_to_string(&path).unwrap().contains("127.0.0.1:5151"));
  }

  #[cfg(unix)]
  #[test]
  fn guarded_edit_does_not_follow_a_legacy_staging_symlink() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let legacy_staging_path = path.with_extension("toml.tmp");
    let victim = dir.path().join("victim");
    std::fs::write(&victim, "do not modify").unwrap();
    symlink(&victim, &legacy_staging_path).unwrap();

    edit_primary_if_unchanged(&path, None, |doc| {
      set_bind(doc);
      Ok(())
    })
    .unwrap();

    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "do not modify");
    assert!(std::fs::symlink_metadata(&legacy_staging_path)
      .unwrap()
      .file_type()
      .is_symlink());
  }

  #[test]
  fn guarded_edit_writes_and_returns_exact_contents_when_preimage_matches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let initial = V2_DOC.as_bytes();
    std::fs::write(&path, initial).unwrap();

    let written = edit_primary_if_unchanged(&path, Some(initial), |doc| {
      set_bind(doc);
      Ok(())
    })
    .unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
    assert!(written.contains("# preserved comment"));
    assert!(written.contains("127.0.0.1:5151"));
  }

  #[test]
  fn guarded_edit_writes_and_returns_exact_contents_when_preimage_remains_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/config.toml");

    let written = edit_primary_if_unchanged(&path, None, |doc| {
      set_bind(doc);
      Ok(())
    })
    .unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
    assert!(written.contains("127.0.0.1:5151"));
  }
}
