use super::*;
use std::path::PathBuf;

const V2: &str = r#"schema_version = 2

[defaults]

# The API comment belongs to the listener.
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"

# Keep this comment with logging.
[service.logging]
target = "stderr"

[service.persistence]
body_max_bytes = 9007199254740993
"#;

fn fixture(contents: &str) -> (tempfile::TempDir, PathBuf) {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("config.toml");
  std::fs::write(&path, contents).unwrap();
  (dir, path)
}

fn edit(section: &str, toml: &str) -> ConfigEdit {
  ConfigEdit {
    section: section.into(),
    toml: toml.into(),
  }
}

fn section<'a>(document: &'a ConfigDocument, id: &str) -> &'a ConfigSection {
  document.sections.iter().find(|section| section.id == id).unwrap()
}

fn field_path(parts: &[&str]) -> Vec<String> {
  parts.iter().map(|part| (*part).to_owned()).collect()
}

#[test]
fn lists_both_areas_and_round_trips_large_integers() {
  let (_dir, path) = fixture(V2);
  let workspace = read_workspace(&path).unwrap();
  assert_eq!(workspace.schema, "v2");
  assert!(workspace.overview.is_some());
  assert!(matches!(
    section(&workspace, "retry_policies").area,
    ConfigArea::Routing
  ));
  assert!(matches!(
    section(&workspace, "providers").area,
    ConfigArea::Configuration
  ));
  assert!(!section(&workspace, "providers").present);
  assert!(workspace.sections.iter().all(|section| section.id != "server"));

  let service = section(&workspace, "service");
  let fields = serde_json::to_value(&service.fields).unwrap();
  let body_size = fields
    .as_array()
    .unwrap()
    .iter()
    .find(|field| field["path"] == serde_json::json!(["persistence", "body_max_bytes"]))
    .unwrap();
  assert_eq!(body_size["value"], "9007199254740993");
  assert_eq!(body_size["kind"], "integer");
}

#[test]
fn saves_multiple_sections_and_preserves_the_order_of_unedited_siblings() {
  let (_dir, path) = fixture(V2);
  let workspace = read_workspace(&path).unwrap();
  let service = edit_workspace_field(
    "service",
    &section(&workspace, "service").toml,
    &field_path(&["logging", "target"]),
    "\"file\"",
  )
  .unwrap();
  let saved = save_workspace(
    &path,
    &workspace.revision,
    vec![
      edit("service", &service.toml),
      edit("model_scores", "[model_scores.\"gpt-*\"]\nopenai = 10\n"),
    ],
  )
  .unwrap();
  let contents = std::fs::read_to_string(&path).unwrap();
  assert!(contents.contains("# The API comment belongs to the listener.\n[listeners.api]"));
  assert!(contents.contains("# Keep this comment with logging.\n[service.logging]\ntarget = \"file\""));
  assert!(contents.find("[listeners.api]") < contents.find("[service.logging]"));
  assert!(contents.contains("body_max_bytes = 9007199254740993"));
  assert_eq!(read_workspace(&path).unwrap().revision, saved.revision);
  assert!(check_workspace_revision(&path, &workspace.revision).is_err());
  assert!(validate_workspace(&path, &workspace.revision, Vec::new()).is_err());
}

#[test]
fn legacy_credentials_and_unknown_sections_are_never_returned_or_rewritten() {
  let (_dir, path) = fixture(
    r#"[server]
port = 4141

[[accounts]]
id = "test-inline"
provider = "openai"
api_key = "fixture-inline-secret"

[unknown_legacy_section]
value = "leave-as-authored"

[usage]
db_path = "fixture.db"
"#,
  );
  let workspace = read_workspace(&path).unwrap();
  assert_eq!(workspace.schema, "legacy");
  let serialized = serde_json::to_string(&workspace).unwrap();
  assert!(!serialized.contains("fixture-inline-secret"));
  assert!(!serialized.contains("unknown_legacy_section"));
  assert!(section(&workspace, "usage").present);
  assert!(workspace.sections.iter().all(|section| section.id != "db"));
  let fields = serde_json::to_value(&section(&workspace, "usage").fields).unwrap();
  assert!(fields
    .as_array()
    .unwrap()
    .iter()
    .any(|field| field["path"] == serde_json::json!(["db_path"])));

  save_workspace(
    &path,
    &workspace.revision,
    vec![edit("server", "[server]\nport = 4142\n")],
  )
  .unwrap();
  let after = std::fs::read_to_string(&path).unwrap();
  assert!(after.contains("port = 4142"));
  assert!(after.contains("api_key = \"fixture-inline-secret\""));
  assert!(after.contains("[unknown_legacy_section]\nvalue = \"leave-as-authored\""));
}

#[test]
fn rejects_invalid_or_cross_section_edits_without_writing() {
  let (_dir, path) = fixture(V2);
  let workspace = read_workspace(&path).unwrap();
  for edits in [
    vec![edit("service", "schema_version = 3\n")],
    vec![edit("service", "fixture-leak = [")],
    vec![edit("accounts", "[accounts]\n")],
    vec![edit("listeners", "")],
    vec![edit("service", "[service]\n"), edit("service", "[service]\n")],
  ] {
    let error = save_workspace(&path, &workspace.revision, edits)
      .unwrap_err()
      .to_string();
    assert!(!error.contains("fixture-leak"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), V2);
  }
}

#[test]
fn malformed_files_and_drafts_report_locations_without_source_snippets() {
  let invalid = "[proxy]\nurl = ['http://test:fixture-malformed-secret@proxy.example'\n";
  let (_dir, path) = fixture(invalid);
  for error in [
    read_workspace(&path).unwrap_err(),
    inspect_workspace_section("proxy", invalid).unwrap_err(),
  ] {
    let message = format!("{error:#}");
    assert!(message.contains("invalid TOML at line"));
    assert!(!message.contains("fixture-malformed-secret"));
    assert!(!message.contains("url ="));
  }
}

#[test]
fn invalid_saved_values_are_available_for_repair_without_source_in_errors() {
  let invalid = V2.replace("127.0.0.1:4141", "not-an-address");
  let (_dir, path) = fixture(&invalid);
  let workspace = read_workspace(&path).unwrap();
  assert!(workspace.overview.is_none());
  assert!(workspace.overview_error.is_some());
  assert!(section(&workspace, "listeners").toml.contains("not-an-address"));
  let draft = edit_workspace_field(
    "listeners",
    &section(&workspace, "listeners").toml,
    &field_path(&["api", "bind"]),
    "\"127.0.0.1:4142\"",
  )
  .unwrap();
  let saved = save_workspace(&path, &workspace.revision, vec![edit("listeners", &draft.toml)]).unwrap();
  assert!(saved.overview.is_some());
}

#[test]
fn protects_credential_urls_without_blocking_sibling_edits() {
  let original = "[proxy]\nurl = 'http://fixture:fixture-password@proxy.example:8000' # keep\nsystem = false\n";
  let (_dir, path) = fixture(original);
  let workspace = read_workspace(&path).unwrap();
  let proxy = section(&workspace, "proxy");
  assert_eq!(proxy.protected_paths, ["proxy.url"]);
  assert!(proxy.toml.contains("<protected credential>"));
  assert!(!serde_json::to_string(&workspace).unwrap().contains("fixture-password"));
  assert_eq!(
    inspect_workspace_section("proxy", &proxy.toml).unwrap().protected_paths,
    ["proxy.url"]
  );
  assert!(edit_workspace_field("proxy", &proxy.toml, &field_path(&["url"]), "").is_err());

  for raw in [
    "[proxy]\nsystem = true\n",
    "[proxy]\nurl = '<protected credential>'\nother = '<protected credential>'\n",
    "[proxy]\nurl = 'http://fixture:new-fixture-password@proxy.example:8000'\n",
  ] {
    assert!(save_workspace(&path, &workspace.revision, vec![edit("proxy", raw)]).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
  }

  let edited = edit_workspace_field("proxy", &proxy.toml, &field_path(&["system"]), "true").unwrap();
  let saved = save_workspace(&path, &workspace.revision, vec![edit("proxy", &edited.toml)]).unwrap();
  let contents = std::fs::read_to_string(&path).unwrap();
  assert!(contents.contains("url = 'http://fixture:fixture-password@proxy.example:8000' # keep"));
  assert!(contents.contains("system = true"));
  assert!(!serde_json::to_string(&saved).unwrap().contains("fixture-password"));
}

#[test]
fn keeps_comment_credentials_private_and_does_not_replace_the_comment() {
  let original = "# Fixture proxy http://fixture:comment-password@proxy.example:8000\n[proxy]\nsystem = false\n";
  let (_dir, path) = fixture(original);
  let workspace = read_workspace(&path).unwrap();
  let proxy = section(&workspace, "proxy");
  assert_eq!(proxy.protected_paths, ["proxy (comments)"]);
  assert_eq!(
    inspect_workspace_section("proxy", &proxy.toml).unwrap().protected_paths,
    ["proxy (comments)"]
  );
  assert!(!proxy.toml.contains("comment-password"));
  assert!(save_workspace(&path, &workspace.revision, vec![edit("proxy", &proxy.toml)]).is_err());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn detects_changed_legacy_fragments_and_does_not_overwrite() {
  let (_dir, path) = fixture("[server]\nport = 4141\n");
  let fragments = tokn_config::paths::config_fragment_dir(&path);
  std::fs::create_dir(&fragments).unwrap();
  let fragment = fragments.join("scores.toml");
  std::fs::write(&fragment, "[model_scores.'gpt-*']\nopenai = 2\n").unwrap();
  let workspace = read_workspace(&path).unwrap();
  assert_eq!(workspace.overlay_paths.len(), 1);
  std::fs::write(&fragment, "[model_scores.'gpt-*']\nopenai = 10\n").unwrap();
  let changed = read_workspace(&path).unwrap();
  assert_ne!(workspace.fragment_revision, changed.fragment_revision);
  assert_eq!(
    section(&workspace, "model_scores").toml,
    section(&changed, "model_scores").toml
  );
  assert!(validate_workspace(&path, &workspace.revision, Vec::new()).is_err());
  assert!(save_workspace(
    &path,
    &workspace.revision,
    vec![edit("server", "[server]\nport = 4142\n")]
  )
  .is_err());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), "[server]\nport = 4141\n");
}

#[test]
fn structured_updates_support_inline_tables_and_missing_sections() {
  let inline = "service = { persistence = { enabled = true } }\n";
  let set = edit_workspace_field("service", inline, &field_path(&["persistence", "enabled"]), "false").unwrap();
  assert_eq!(
    set.toml.parse::<DocumentMut>().unwrap()["service"]["persistence"]["enabled"].as_bool(),
    Some(false)
  );
  let set = edit_workspace_field(
    "service",
    &set.toml,
    &field_path(&["outbound", "use_system_proxy"]),
    "true",
  )
  .unwrap();
  assert_eq!(
    set.toml.parse::<DocumentMut>().unwrap()["service"]["outbound"]["use_system_proxy"].as_bool(),
    Some(true)
  );
  let unset = edit_workspace_field("logging", "", &field_path(&["target"]), "").unwrap();
  assert!(!unset.present);
  assert!(edit_workspace_field("logging", "", &field_path(&["target"]), "[]").is_err());
}

#[test]
fn keeps_proxy_rule_order_across_an_unrelated_save_and_accepts_intentional_reorder() {
  let first = "[[bindings]]\nid = 'api'\nlistener = 'proxy'\naction = { kind = 'reject' }\nhosts = ['api.example']\n";
  let second = "[[bindings]]\nid = 'write'\nlistener = 'proxy'\naction = { kind = 'reject' }\nmethods = ['POST']\n";
  let original = format!(
    "schema_version = 2\n\n[listeners.proxy]\nkind = 'forward_proxy'\nbind = '127.0.0.1:4141'\nclient_auth = 'none'\ndefault_connect = 'reject'\ndefault_http_action = {{ kind = 'reject' }}\n\n{first}\n{second}"
  );
  let (_dir, path) = fixture(&original);
  let workspace = read_workspace(&path).unwrap();
  assert!(workspace.overview.is_some(), "{:?}", workspace.overview_error);
  assert!(
    section(&workspace, "bindings").toml.find("id = 'api'") < section(&workspace, "bindings").toml.find("id = 'write'")
  );
  let saved = save_workspace(
    &path,
    &workspace.revision,
    vec![edit("service", "[service.logging]\ntarget = 'stderr'\n")],
  )
  .unwrap();
  assert_eq!(section(&workspace, "bindings").toml, section(&saved, "bindings").toml);
  let reordered = save_workspace(
    &path,
    &saved.revision,
    vec![edit("bindings", &format!("{second}\n{first}"))],
  )
  .unwrap();
  let contents = std::fs::read_to_string(&path).unwrap();
  assert!(contents.find("id = 'write'") < contents.find("id = 'api'"));
  assert!(section(&reordered, "service").toml.contains("target = 'stderr'"));
}
