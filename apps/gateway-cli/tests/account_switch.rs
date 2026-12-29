use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn fixture() -> tempfile::TempDir {
  let home = tempfile::tempdir().unwrap();
  fs::write(
    home.path().join("config.toml"),
    r#"schema_version = 2
[defaults]
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[service.logging]
target = "stderr"
"#,
  )
  .unwrap();
  fs::write(
    home.path().join("auth.yaml"),
    r#"version: 1
accounts:
  - { id: personal, provider: codex, tier: active, access_token: fake-personal }
  - { id: work, provider: codex, tier: fallback, access_token: fake-work }
  - { id: retired, provider: codex, enabled: false }
  - { id: other, provider: openai, api_key: fake-other }
"#,
  )
  .unwrap();
  home
}

fn account(home: &Path, args: &[&str]) -> Output {
  Command::new(env!("CARGO_BIN_EXE_tokn-gateway"))
    .env("TOKN_ROUTER_HOME", home)
    .env("HOME", home)
    .env_remove("RUST_LOG")
    .arg("account")
    .args(args)
    .stdin(Stdio::null())
    .output()
    .unwrap()
}

#[test]
fn switch_without_a_terminal_or_with_mismatched_scope_preserves_credentials() {
  let home = fixture();
  let auth = home.path().join("auth.yaml");
  let before = fs::read(&auth).unwrap();
  for args in [&["switch"][..], &["switch", "--provider", "codex"]] {
    let output = account(home.path(), args);
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("terminal") && error.contains("--only"), "{error}");
  }
  let output = account(home.path(), &["switch", "--provider", "codex", "--only", "other"]);
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("does not belong"));
  assert_eq!(fs::read(auth).unwrap(), before);
}

#[test]
fn scripted_switch_only_enables_disabled_accounts_when_requested() {
  let home = fixture();
  for (args, expected) in [
    (&["switch", "--only", "retired"][..], "retired (codex) [active]"),
    (&["switch", "--only", "personal"], "retired (codex) [fallback]"),
  ] {
    let output = account(home.path(), args);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let status = account(home.path(), &["status", "--provider", "codex", "--no-quota"]);
    assert!(String::from_utf8_lossy(&status.stdout).contains(expected));
  }

  let home = fixture();
  let output = account(
    home.path(),
    &["switch", "--all", "--provider", "codex", "--include-disabled"],
  );
  assert!(output.status.success());
  let status = account(home.path(), &["status", "--provider", "codex", "--no-quota"]);
  assert!(String::from_utf8_lossy(&status.stdout).contains("retired (codex) [active]"));
}

#[test]
fn scripted_switch_and_offline_views_share_the_same_tiers() {
  let home = fixture();
  let output = account(home.path(), &["switch", "--only", "work"]);
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  #[cfg(unix)]
  assert!(String::from_utf8_lossy(&output.stderr).contains("tokn-gateway reload"));

  let status = account(home.path(), &["status", "--provider", "codex", "--no-quota"]);
  assert!(status.status.success());
  let text = String::from_utf8(status.stdout).unwrap();
  assert!(text.contains("work (codex) [active]"));
  assert!(text.contains("personal (codex) [fallback]"));
  assert!(text.contains("retired (codex) [disabled]"));
  assert!(!text.contains("other") && !text.contains("fake-") && !text.contains("quota"));

  let output = account(home.path(), &["switch", "--all", "--provider", "codex"]);
  assert!(output.status.success());
  let list = account(home.path(), &["list", "--provider", "codex", "--no-quota"]);
  assert!(list.status.success());
  let text = String::from_utf8(list.stdout).unwrap();
  assert!(text.contains("[A] personal") && text.contains("[A] work") && text.contains("[D] retired"));
  assert!(!text.contains("other"));
}

#[cfg(unix)]
#[test]
fn reload_failure_reports_the_saved_change_and_allows_retrying_without_a_rewrite() {
  let home = fixture();
  let args = ["switch", "--only", "work", "--reload"];
  let output = account(home.path(), &args);
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("saved on disk"));
  let auth = home.path().join("auth.yaml");
  let saved = fs::read(&auth).unwrap();
  let retry = account(home.path(), &args);
  assert!(!retry.status.success());
  assert!(String::from_utf8_lossy(&retry.stdout).contains("no changes"));
  assert!(String::from_utf8_lossy(&retry.stderr).contains("saved on disk"));
  assert_eq!(fs::read(auth).unwrap(), saved);
}
