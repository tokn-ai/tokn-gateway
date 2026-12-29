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
fn unversioned_files_are_rejected_without_exposing_credentials_or_writing() {
  let original = "[server]\nport = 4141\n[accounts.example]\napi_key = 'private-fixture'\n";
  let (_dir, path) = fixture(original);
  for error in [
    read_workspace(&path).unwrap_err(),
    save_workspace(&path, "", vec![]).unwrap_err(),
  ] {
    assert!(error.to_string().contains("schema_version"));
    assert!(!format!("{error:#}").contains("private-fixture"));
  }
  assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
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
  let invalid = "[service.outbound]\nproxy_url = ['http://test:fixture-malformed-secret@proxy.example'\n";
  let (_dir, path) = fixture(invalid);
  for error in [
    read_workspace(&path).unwrap_err(),
    inspect_workspace_section("service", invalid).unwrap_err(),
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
  let original = format!("{V2}\n[service.outbound]\nproxy_url = 'http://fixture:fixture-password@proxy.example:8000' # keep\nuse_system_proxy = false\n");
  let (_dir, path) = fixture(&original);
  let workspace = read_workspace(&path).unwrap();
  let proxy = section(&workspace, "service");
  assert_eq!(proxy.protected_paths, ["service.outbound.proxy_url"]);
  assert!(proxy.toml.contains("<protected credential>"));
  assert!(!serde_json::to_string(&workspace).unwrap().contains("fixture-password"));
  assert_eq!(
    inspect_workspace_section("service", &proxy.toml)
      .unwrap()
      .protected_paths,
    ["service.outbound.proxy_url"]
  );
  assert!(edit_workspace_field("service", &proxy.toml, &field_path(&["outbound", "proxy_url"]), "").is_err());

  for raw in [
    "[service.outbound]\nuse_system_proxy = true\n",
    "[service.outbound]\nproxy_url = '<protected credential>'\nother = '<protected credential>'\n",
    "[service.outbound]\nproxy_url = 'http://fixture:new-fixture-password@proxy.example:8000'\n",
  ] {
    assert!(save_workspace(&path, &workspace.revision, vec![edit("service", raw)]).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
  }

  let edited = edit_workspace_field(
    "service",
    &proxy.toml,
    &field_path(&["persistence", "enabled"]),
    "false",
  )
  .unwrap();
  let saved = save_workspace(&path, &workspace.revision, vec![edit("service", &edited.toml)]).unwrap();
  let contents = std::fs::read_to_string(&path).unwrap();
  assert!(contents.contains("proxy_url = 'http://fixture:fixture-password@proxy.example:8000' # keep"));
  assert!(contents.contains("enabled = false"));
  assert!(!serde_json::to_string(&saved).unwrap().contains("fixture-password"));
}

#[test]
fn keeps_comment_credentials_private_and_does_not_replace_the_comment() {
  let original = format!("{V2}\n# Fixture proxy http://fixture:comment-password@proxy.example:8000\n[service.outbound]\nuse_system_proxy = false\n");
  let (_dir, path) = fixture(&original);
  let workspace = read_workspace(&path).unwrap();
  let proxy = section(&workspace, "service");
  assert_eq!(proxy.protected_paths, ["service (comments)"]);
  assert_eq!(
    inspect_workspace_section("service", &proxy.toml)
      .unwrap()
      .protected_paths,
    ["service (comments)"]
  );
  assert!(!proxy.toml.contains("comment-password"));
  assert!(save_workspace(&path, &workspace.revision, vec![edit("service", &proxy.toml)]).is_err());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn revision_tracks_only_the_primary_v2_document() {
  let (dir, path) = fixture(V2);
  let workspace = read_workspace(&path).unwrap();
  let fragments = dir.path().join("config.d");
  std::fs::create_dir(&fragments).unwrap();
  std::fs::write(fragments.join("scores.toml"), "not valid TOML").unwrap();
  assert_eq!(read_workspace(&path).unwrap().revision, workspace.revision);
  save_workspace(&path, &workspace.revision, vec![]).unwrap();
  let changed = V2.replace("4141", "4142");
  std::fs::write(&path, &changed).unwrap();
  assert!(save_workspace(&path, &workspace.revision, vec![edit("defaults", "")]).is_err());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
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
  let unset = edit_workspace_field("service", "", &field_path(&["logging", "target"]), "").unwrap();
  assert!(!unset.present);
  assert!(edit_workspace_field("service", "", &field_path(&["logging", "target"]), "[]").is_err());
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

#[test]
fn saves_trailing_section_comments_once_without_losing_the_next_header() {
  let (_dir, path) = fixture(V2);
  let initial = read_workspace(&path).unwrap();
  let draft = format!("{}\n# End of API settings\n", section(&initial, "listeners").toml);
  let saved = save_workspace(&path, &initial.revision, vec![edit("listeners", &draft)]).unwrap();
  let contents = std::fs::read_to_string(&path).unwrap();
  assert!(contents.contains("client_auth = \"none\"\n\n# End of API settings\n\n# Keep this comment with logging."));
  let again = section(&saved, "listeners").toml.replace("4141", "4143");
  save_workspace(&path, &saved.revision, vec![edit("listeners", &again)]).unwrap();
  assert_eq!(
    std::fs::read_to_string(&path)
      .unwrap()
      .matches("# End of API settings")
      .count(),
    1
  );
}
