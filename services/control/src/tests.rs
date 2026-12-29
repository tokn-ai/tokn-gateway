use super::*;
use serde_json::json;
use std::fs;

#[test]
fn commands_do_not_select_processes_files_or_credentials() {
  for input in [
    json!({"command": "start_gateway"}),
    json!({"command": "stop_gateway"}),
    json!({"command": "read_configuration", "path": "/arbitrary/file"}),
    json!({"command": "list_accounts", "auth_path": "/arbitrary/file"}),
    json!({"command":"edit_account","revision":"abc","edit":{"id":"id","action":"update","activation":"only","access_token":"token"}}),
    json!({"command":"inspect_query","query":{"kind":"info","requests_dir":"/arbitrary/file"}}),
  ] {
    assert!(serde_json::from_value::<Command>(input.clone()).is_err(), "{input}");
  }
}

#[tokio::test]
async fn browser_rejects_desktop_credential_sources_before_provider_access() {
  let dir = tempfile::tempdir().unwrap();
  let control = Control::new(dir.path().join("config.toml"), dir.path().join("auth.yaml"));
  for source in ["file", "env", "codex", "unknown"] {
    let command = serde_json::from_value(json!({
      "command":"import_account",
      "request":{"id":"demo","source":source,"provider":"codex","flavor":"api_key","value":"do-not-echo"}
    }))
    .unwrap();
    let error = control.execute(command, |_| {}).await.unwrap_err();
    let message = serde_json::to_string(&error).unwrap();
    assert!(message.contains("desktop app"));
    assert!(!message.contains("do-not-echo"));
  }
  assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn malformed_store_is_not_an_empty_directory_and_does_not_leak_details() {
  let dir = tempfile::tempdir().unwrap();
  let auth = dir.path().join("auth.yaml");
  let control = Control::new(dir.path().join("config.toml"), auth.clone());
  let directory = control.execute(Command::ListAccounts {}, |_| {}).await.unwrap();
  assert_eq!(directory["accounts"], json!([]));
  let invalid = "accounts: [access_token: [sensitive-value";
  fs::write(&auth, invalid).unwrap();
  let edit = serde_json::from_value(json!({
    "command":"edit_account", "revision":directory["revision"],
    "edit":{"action":"remove","id":"demo"}
  }))
  .unwrap();
  for command in [Command::ListAccounts {}, edit] {
    let error = control.execute(command, |_| {}).await.unwrap_err();
    let message = serde_json::to_string(&error).unwrap();
    assert!(!message.contains("sensitive-value"));
    assert!(!message.contains("auth.yaml"));
  }
  assert_eq!(fs::read_to_string(auth).unwrap(), invalid);
}

#[tokio::test]
async fn apply_checks_the_saved_revision_before_and_after_reloading() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("config.toml");
  let text = "schema_version=2\n[listeners.api]\nkind='llm_api'\nbind='127.0.0.1:4141'\nclient_auth='none'\n";
  fs::write(&path, text).unwrap();
  let saved = config::read_workspace(&path).unwrap();
  let stale = config::apply(path.clone(), "stale".into(), async { panic!("must not reload") })
    .await
    .unwrap_err();
  assert!(stale.contains("changed on disk"));
  let during = config::apply(path.clone(), saved.revision, async {
    fs::write(&path, format!("{text}\n# external edit\n")).unwrap();
    Ok("reloaded".into())
  })
  .await
  .unwrap_err();
  assert!(during.contains("changed during Apply"));
}
