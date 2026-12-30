//! The desktop webview and the browser use the same typed operations. Paths
//! are supplied by the process hosting the UI, never by a client request.
mod accounts;
pub mod config;
mod data;
mod inspect;
#[cfg(unix)]
pub mod runtime;

pub use accounts::LoginProgress;
use accounts::{ImportRequest, Logins};
use config::ConfigEdit;
use inspect::InspectQuery;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokn_accounts::management::AccountEdit;
use tokn_viewer::DbPaths;

pub struct Control {
  config_path: PathBuf,
  auth_path: PathBuf,
  local_imports: bool,
  logins: Logins,
}

/// Native process lifecycle operations remain in the desktop application.
#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
  GatewayRuntimeStatus {
    include_persistence: Option<bool>,
  },
  ReadGatewayConfiguration {},
  ReadConfiguration {},
  ValidateConfiguration {
    revision: String,
    edits: Vec<ConfigEdit>,
  },
  SaveConfiguration {
    revision: String,
    edits: Vec<ConfigEdit>,
  },
  InspectConfigurationSection {
    section: String,
    toml: String,
  },
  EditConfigurationField {
    section: String,
    toml: String,
    path: Vec<String>,
    value: String,
  },
  ListAccounts {},
  AccountProviders {},
  EditAccount {
    revision: String,
    edit: AccountEdit,
  },
  ProbeAccount {
    id: String,
    force: bool,
  },
  ImportAccount {
    request: ImportRequest,
  },
  BeginAccountLogin {
    id: String,
    provider: String,
  },
  CompleteAccountLogin {
    login_id: String,
  },
  CancelAccountLogin {
    login_id: String,
  },
  ReadUsage {},
  ReadTrendsPeriod {
    end_day: String,
    days: u16,
  },
  ReadOperationBreakdown {
    day: String,
    cursor: String,
  },
  ReadTranscriptionActivity {
    day: String,
  },
  ReadStorageSummary {},
  ReadRecentRequests {
    active_starts_ms: Vec<i64>,
  },
  ReadLiveRequests {},
  InspectQuery {
    query: InspectQuery,
  },
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Error {
  Message(String),
  Inspect(inspect::ApiError),
}

impl From<String> for Error {
  fn from(message: String) -> Self {
    Self::Message(message)
  }
}

pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, String> {
  tokio::task::spawn_blocking(f)
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| format!("{error:#}"))
}

fn response(value: impl Serialize) -> Result<Value, Error> {
  serde_json::to_value(value).map_err(|error| Error::Message(error.to_string()))
}

impl Control {
  pub fn new(config_path: PathBuf, auth_path: PathBuf) -> Self {
    Self {
      config_path,
      auth_path,
      local_imports: false,
      logins: Logins::default(),
    }
  }

  /// Only the native application can import credentials from local files,
  /// other applications, or the process environment.
  pub fn with_local_imports(mut self) -> Self {
    self.local_imports = true;
    self
  }

  pub fn config_path(&self) -> &Path {
    &self.config_path
  }

  // TOML parsing and SQLite reads run on the blocking pool in both hosts.
  async fn on_disk<T: Serialize>(
    &self,
    operation: impl FnOnce(&Path) -> anyhow::Result<T> + Send + 'static,
  ) -> Result<Value, Error> {
    let path = self.config_path.clone();
    blocking(move || Ok(serde_json::to_value(operation(&path)?)?))
      .await
      .map_err(Error::Message)
  }

  async fn query<T: Serialize>(
    &self,
    operation: impl FnOnce(&DbPaths) -> anyhow::Result<T> + Send + 'static,
  ) -> Result<Value, Error> {
    self
      .on_disk(move |path| {
        let paths = config::load_from(path)?.service().persistence().resolve_paths()?;
        operation(&paths)
      })
      .await
  }

  pub async fn execute(&self, command: Command, progress: impl Fn(LoginProgress) + Send) -> Result<Value, Error> {
    use Command::*;
    match command {
      InspectQuery { query } => inspect::inspect_query(self.config_path.clone(), query)
        .await
        .map_err(Error::Inspect),
      ListAccounts {} => response(self.list_accounts().await?),
      AccountProviders {} => response(self.account_providers().await?),
      EditAccount { revision, edit } => response(self.edit_account(revision, edit).await?),
      ProbeAccount { id, force } => response(self.probe_account(id, force).await?),
      ImportAccount { request } => {
        self.import_account(request).await?;
        Ok(Value::Null)
      }
      BeginAccountLogin { id, provider } => response(self.begin_account_login(id, provider).await?),
      CompleteAccountLogin { login_id } => {
        self.complete_account_login(progress, login_id).await?;
        Ok(Value::Null)
      }
      CancelAccountLogin { login_id } => {
        self.cancel_account_login(login_id).await?;
        Ok(Value::Null)
      }
      #[cfg(unix)]
      GatewayRuntimeStatus { include_persistence } => response(
        runtime::runtime_status(&self.config_path, include_persistence.unwrap_or(false))
          .await
          .map_err(|error| error.to_string())?,
      ),
      #[cfg(unix)]
      ReadLiveRequests {} => response(
        runtime::live_requests(self.config_path.clone())
          .await
          .map_err(|error| error.to_string())?,
      ),
      #[cfg(not(unix))]
      GatewayRuntimeStatus { .. } | ReadLiveRequests {} => Ok(Value::Null),
      ReadGatewayConfiguration {} => self.on_disk(config::gateway_configuration).await,
      ReadConfiguration {} => self.on_disk(config::read_workspace).await,
      ValidateConfiguration { revision, edits } => {
        self
          .on_disk(move |path| config::validate_workspace(path, &revision, edits))
          .await
      }
      SaveConfiguration { revision, edits } => {
        self
          .on_disk(move |path| config::save_workspace(path, &revision, edits))
          .await
      }
      InspectConfigurationSection { section, toml } => {
        self
          .on_disk(move |_| config::inspect_workspace_section(&section, &toml))
          .await
      }
      EditConfigurationField {
        section,
        toml,
        path,
        value,
      } => {
        self
          .on_disk(move |_| config::edit_workspace_field(&section, &toml, &path, &value))
          .await
      }
      ReadUsage {} => self.query(data::usage).await,
      ReadTrendsPeriod { end_day, days } => {
        self
          .query(move |paths| Ok(tokn_viewer::trends_period(paths, &end_day, days)?))
          .await
      }
      ReadOperationBreakdown { day, cursor } => {
        self
          .query(move |paths| Ok(tokn_viewer::operation_breakdown(paths, &day, &cursor)?))
          .await
      }
      ReadTranscriptionActivity { day } => {
        self
          .query(move |paths| Ok(tokn_viewer::transcription_activity(&paths.requests_dir, &day)?))
          .await
      }
      ReadStorageSummary {} => self.query(|paths| Ok(tokn_viewer::storage_summary(paths)?)).await,
      ReadRecentRequests { active_starts_ms } => {
        self
          .query(move |paths| data::recent_requests(paths, &active_starts_ms))
          .await
      }
    }
  }
}

#[cfg(test)]
mod tests;
