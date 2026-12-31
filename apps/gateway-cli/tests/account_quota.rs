use reqwest::Method;
use serde_json::json;
use std::{fs, path::Path};
use tokn_mock_server::{MockAuthConfig, MockEndpoint, MockLlmConfig, MockLlmServer, MockResponse, MockRoute};

async fn account(home: &Path, args: &[&str]) -> String {
  let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_tokn-gateway"))
    .env("TOKN_ROUTER_HOME", home)
    .env("HOME", home)
    .env("NO_PROXY", "127.0.0.1,localhost")
    .arg("account")
    .args(args)
    .output()
    .await
    .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap()
}

#[tokio::test]
async fn codex_credits_share_the_usage_probe_and_respect_offline_mode() {
  let server = MockLlmServer::start(
    MockLlmConfig::default()
      .with_auth(MockAuthConfig::bearer(["test-token"]))
      .with_route(MockRoute::new(
        MockEndpoint::Custom {
          method: Method::GET,
          path: "/backend-api/wham/usage".into(),
        },
        MockResponse::json(json!({
          "plan_type": "plus",
          "credits": {"has_credits": true, "unlimited": false, "balance": "12.50"},
          "rate_limit": {"primary_window": {"used_percent": 17, "limit_window_seconds": 18000, "reset_at": 1900000000}}
        })),
      )),
  )
  .await;
  let home = tempfile::tempdir().unwrap();
  fs::write(
    home.path().join("config.toml"),
    format!(
      r#"schema_version = 2
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[providers.codex]
base_url = "{}"
"#,
      server.url("/backend-api/codex")
    ),
  )
  .unwrap();
  fs::write(
    home.path().join("auth.yaml"),
    "version: 1\naccounts:\n  - { id: work, provider: codex, access_token: test-token }\n",
  )
  .unwrap();

  let list = account(home.path(), &["list", "--provider", "codex"]).await;
  assert!(list.contains("plan        : plus"), "{list}");
  assert!(list.contains("5h usage    : 17.0%"), "{list}");
  assert!(list.contains("credits     : 12.50"), "{list}");
  assert!(!list.contains("test-token"));
  assert_eq!(server.requests().len(), 1);

  let status = account(home.path(), &["status", "work"]).await;
  assert!(status.contains("5h usage: 17.0% used · credits: 12.50"), "{status}");
  let offline = account(home.path(), &["list", "--no-quota"]).await;
  assert!(!offline.contains("credits"));
  assert_eq!(server.requests().len(), 2);
}
