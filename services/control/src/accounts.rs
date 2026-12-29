use crate::{blocking, Control};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{watch, Mutex};
use tokn_accounts::{
  context::ConfigContext,
  management::{self, AccountDirectory, AccountEdit, AccountProbe, ProviderOptions},
};
use tokn_auth::{CredentialFlavor, CredentialSource, DeviceCodeHandle};

#[derive(Default)]
pub(crate) struct Logins(Mutex<HashMap<String, Arc<PendingLogin>>>);
struct PendingLogin {
  provider: tokn_accounts::context::ResolvedProviderAuth,
  client: reqwest::Client,
  account_id: String,
  handle: Mutex<Option<DeviceCodeHandle>>,
  cancel: watch::Sender<bool>,
  expires: tokio::time::Instant,
}

impl Control {
  async fn context(&self) -> Result<ConfigContext, String> {
    let path = self.config_path.clone();
    blocking(move || ConfigContext::load(Some(&path)))
      .await
      .map_err(|_| "Unable to load the account provider configuration".into())
  }

  pub(crate) async fn account_providers(&self) -> Result<Vec<ProviderOptions>, String> {
    let context = self.context().await?;
    let mut providers =
      management::providers(&context).map_err(|_| "Unable to resolve configured account providers")?;
    if !self.local_imports {
      for provider in &mut providers {
        provider.sources.retain(|source| source == "string");
      }
      providers.retain(|provider| provider.device_login || !provider.sources.is_empty());
    }
    Ok(providers)
  }

  pub(crate) async fn list_accounts(&self) -> Result<AccountDirectory, String> {
    let path = self.auth_path.clone();
    blocking(move || management::list(Some(&path)))
      .await
      .map_err(|_| "Unable to read the credential store. Check its format and permissions.".into())
  }

  pub(crate) async fn edit_account(&self, revision: String, edit: AccountEdit) -> Result<AccountDirectory, String> {
    let path = self.auth_path.clone();
    blocking(move || management::edit(Some(&path), &revision, edit))
      .await
      .map_err(|_| "Account was not changed. Refresh the list to check for other edits, then try again.".into())
  }

  pub(crate) async fn probe_account(&self, id: String, force: bool) -> Result<AccountProbe, String> {
    let context = self.context().await?;
    let path = self.auth_path.clone();
    // The auth service performs a locked transaction across token exchange and
    // disk writes. Keep that work off the UI/runtime thread.
    let runtime = tokio::runtime::Handle::current();
    blocking(move || runtime.block_on(management::probe(&context, Some(&path), &id, force)))
      .await
      .map_err(|_| "Unable to check this account. The store may be busy. Retry shortly.".into())
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
  id: String,
  provider: String,
  source: String,
  value: String,
  flavor: String,
}

impl Control {
  pub(crate) async fn import_account(&self, request: ImportRequest) -> Result<(), String> {
    if !self.local_imports && request.source != "string" {
      return Err("Import from files and environment variables is available in the desktop app.".into());
    }
    let context = self.context().await?;
    let provider = context
      .resolve_provider(&request.provider)
      .map_err(|_| "Provider is not available in the current configuration")?;
    let generated = request.id.trim().is_empty();
    let id = request.id.trim().to_string();
    if !generated {
      let path = self.auth_path.clone();
      blocking(move || management::validate_new_id(Some(&path), &id))
        .await
        .map_err(|_| "Account ID is invalid, already exists, or the credential store cannot be read")?;
    }
    let flavor = match request.flavor.as_str() {
      "api_key" => CredentialFlavor::ApiKey,
      "refresh_token" => CredentialFlavor::RefreshToken,
      _ => return Err("Unknown credential type".into()),
    };
    let source = match request.source.as_str() {
      "string" => CredentialSource::String {
        value: request.value,
        flavor,
      },
      "env" => CredentialSource::Env {
        env_var: request.value,
        flavor,
      },
      "file" => CredentialSource::File {
        path: request.value.into(),
        flavor,
      },
      other => {
        let key = provider
          .auth()
          .custom_credential_sources()
          .iter()
          .find(|&&key| key == other)
          .ok_or("Unsupported credential source")?;
        CredentialSource::Custom {
          key,
          value: (!request.value.trim().is_empty()).then_some(request.value),
        }
      }
    };
    let client = context
      .build_http_client(false)
      .map_err(|_| "Unable to build provider HTTP client")?;
    let runtime = tokio::runtime::Handle::current();
    let path = self.auth_path.clone();
    blocking(move || {
      runtime.block_on(async move {
        let account = tokio::time::timeout(
          Duration::from_secs(60),
          management::import_account(&client, &provider, request.id.trim().to_string(), source),
        )
        .await??;
        if generated {
          management::insert_generated(Some(&path), account)
        } else {
          management::insert(Some(&path), account)
        }
      })
    })
    .await
    .map_err(|_| {
      "Import failed. Check the credential, connection and account ID. Existing accounts were preserved.".into()
    })
  }
}

#[derive(Serialize)]
pub(crate) struct LoginTicket {
  login_id: String,
  user_code: String,
  verification_uri: String,
  expires_in: u64,
}

impl Control {
  pub(crate) async fn begin_account_login(&self, id: String, provider: String) -> Result<LoginTicket, String> {
    let id = id.trim().to_string();
    let account_id = id.clone();
    if !id.is_empty() {
      let path = self.auth_path.clone();
      blocking(move || management::validate_new_id(Some(&path), &account_id))
        .await
        .map_err(|_| "Account ID is invalid, already exists, or the credential store cannot be read")?;
    }
    let context = self.context().await?;
    let provider = context
      .resolve_provider(&provider)
      .map_err(|_| "Provider is not available in the current configuration")?;
    if !provider.auth().supports_device_flow() {
      return Err("This provider does not support device login. Import a credential instead.".into());
    }
    let client = context
      .build_http_client(false)
      .map_err(|_| "Unable to build provider HTTP client")?;
    let handle = tokio::time::timeout(Duration::from_secs(20), provider.auth().request_device_code(&client))
      .await
      .map_err(|_| "Device code request timed out")?
      .map_err(|_| "Unable to request a device code from the provider")?;
    // Only provider-generated HTTPS verification links are exposed to the UI.
    if !handle.verification_uri.starts_with("https://") {
      return Err("Provider returned an invalid verification URL".into());
    }
    let login_id = uuid::Uuid::new_v4().to_string();
    let ticket = LoginTicket {
      login_id: login_id.clone(),
      user_code: handle.user_code.clone(),
      verification_uri: handle.verification_uri.clone(),
      expires_in: handle.expires_in,
    };
    let (cancel, _) = watch::channel(false);
    let mut pending = self.logins.0.lock().await;
    pending.retain(|_, login| login.expires > tokio::time::Instant::now());
    if pending.len() >= 4 {
      return Err("Cancel an existing login before starting another".into());
    }
    pending.insert(
      login_id,
      Arc::new(PendingLogin {
        provider,
        client,
        account_id: id,
        expires: tokio::time::Instant::now() + Duration::from_secs(handle.expires_in.min(900)),
        handle: Mutex::new(Some(handle)),
        cancel,
      }),
    );
    Ok(ticket)
  }
}

#[derive(Clone, Serialize)]
pub struct LoginProgress {
  login_id: String,
  phase: &'static str,
}

impl Control {
  pub(crate) async fn complete_account_login(
    &self,
    progress: impl Fn(LoginProgress) + Send,
    login_id: String,
  ) -> Result<(), String> {
    let login = self
      .logins
      .0
      .lock()
      .await
      .get(&login_id)
      .cloned()
      .ok_or("Login expired or was cancelled")?;
    let handle = login
      .handle
      .lock()
      .await
      .take()
      .ok_or("Login is already being completed")?;
    progress(LoginProgress {
      login_id: login_id.clone(),
      phase: "waiting",
    });
    let result = async {
      let outcome = await_login(&login, handle).await?;
      progress(LoginProgress {
        login_id: login_id.clone(),
        phase: "saving",
      });
      let account = management::device_account(&login.provider, login.account_id.clone(), outcome);
      let generated = login.account_id.is_empty();
      let path = self.auth_path.clone();
      blocking(move || {
        if generated {
          management::insert_generated(Some(&path), account)
        } else {
          management::insert(Some(&path), account)
        }
      })
      .await
      .map_err(|_| "Sign-in succeeded but saving failed. Check that the account ID is unique and retry.".to_string())
    }
    .await;
    self.logins.0.lock().await.remove(&login_id);
    progress(LoginProgress {
      login_id,
      phase: if result.is_ok() { "complete" } else { "ended" },
    });
    result
  }

  pub(crate) async fn cancel_account_login(&self, login_id: String) -> Result<(), String> {
    if let Some(login) = self.logins.0.lock().await.remove(&login_id) {
      login.cancel.send_replace(true);
    }
    Ok(())
  }
}

async fn await_login(login: &PendingLogin, handle: DeviceCodeHandle) -> Result<tokn_auth::DeviceFlowOutcome, String> {
  let mut cancelled = login.cancel.subscribe();
  if *cancelled.borrow() {
    return Err("Login cancelled".into());
  }
  if login.expires <= tokio::time::Instant::now() {
    return Err("Login expired; request a new code".into());
  }
  tokio::select! {
    _ = cancelled.changed() => Err("Login cancelled".into()),
    result = tokio::time::timeout_at(login.expires, login.provider.auth().poll_device_code(&login.client, handle)) => {
      result.map_err(|_| "Login expired; request a new code")?.map_err(|_| "Login failed or was declined; request a new code".into())
    },
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  async fn cancelled_or_expired_login_never_contacts_provider() {
    for cancelled in [false, true] {
      let (cancel, _) = watch::channel(cancelled);
      let login = PendingLogin {
        provider: tokn_accounts::context::ResolvedProviderAuth::preset("github-copilot").unwrap(),
        client: reqwest::Client::new(),
        account_id: "test".into(),
        handle: Mutex::new(None),
        cancel,
        expires: tokio::time::Instant::now() - Duration::from_secs(1),
      };
      let handle = DeviceCodeHandle {
        device_code: "private-code".into(),
        user_code: "public-code".into(),
        verification_uri: "https://github.com/login/device".into(),
        expires_in: 1,
        interval: 1,
      };
      let error = await_login(&login, handle).await.unwrap_err();
      assert!(error.contains(if cancelled { "cancelled" } else { "expired" }));
      assert!(!error.contains("private-code"));
    }
  }
}
