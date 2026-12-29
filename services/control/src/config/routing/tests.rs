use super::*;
use crate::config::{read_workspace, save_workspace, ConfigDocument, ConfigEdit};

fn value<'a>(fields: &'a [RoutingSummaryField], label: &str) -> &'a str {
  &fields
    .iter()
    .find(|field| field.label == label)
    .expect("summary field missing")
    .value
}

fn read(contents: &str) -> ConfigDocument {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("config.toml");
  std::fs::write(&path, contents).unwrap();
  read_workspace(&path).unwrap()
}

fn section_toml<'a>(document: &'a ConfigDocument, id: &str) -> &'a str {
  &document.sections.iter().find(|section| section.id == id).unwrap().toml
}

#[test]
fn defaults_expand_into_a_profile_and_route_with_authored_provenance() {
  let document = read(
    r#"schema_version = 2
[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[defaults]
providers = ["openai"]
[defaults.account_pool]
accounts = ["work", "personal"]
strategy = "round_robin"
[model_scores."gpt-*"]
openai = 10
"#,
  );
  assert!(document.overview_error.is_none());
  let overview = document.overview.unwrap();
  assert_eq!(overview.model_scores.len(), 1);
  let rule = &overview.model_scores[0];
  assert_eq!(rule.pattern, "gpt-*");
  assert_eq!(rule.section, r#"model_scores."gpt-*""#);
  assert_eq!(rule.scores[0].provider, "openai");
  assert_eq!(rule.scores[0].score, 10);
  assert_eq!(rule.scores[0].source.path, document.config_path);
  assert_eq!(overview.profiles.len(), 1);
  assert_eq!(overview.routes.len(), 1);
  let profile = &overview.profiles[0];
  assert_eq!(profile.id, "default");
  assert_eq!(profile.route_id, "default");
  assert_eq!(profile.api_path.as_deref(), Some("/v1"));
  assert_eq!(profile.source.section, "defaults");
  assert!(profile.source.generated);
  assert_eq!(value(&profile.fields, "Account selection"), "personal, work");
  assert_eq!(value(&profile.fields, "Pool strategy"), "Round robin");
  let route = &overview.routes[0];
  assert_eq!(route.used_by, ["default"]);
  assert_eq!(route.source.section, "defaults");
  assert!(route.source.generated);
  assert_eq!(value(&route.fields, "Provider restrictions"), "openai");
  assert!(!route.fields.iter().any(|field| field.label == "Account selection"));
}

#[test]
fn shared_routes_keep_profile_pools_separate_and_expose_retry_policy() {
  let document = read(
    r#"schema_version = 2
[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[profiles.work]
route = "shared"
[profiles.work.account_pool]
accounts = ["work-account"]
[profiles."personal.daily"]
route = "shared"
[profiles."personal.daily".account_pool]
accounts = ["personal-account"]
[routes.shared]
kind = "managed"
providers = ["openai"]
provider = { kind = "fixed", provider = "openai" }
model = { kind = "qualified", namespace = "provider" }
operation = "preserve"
retry = { kind = "recoverable", policy = "standard" }
[retry_policies.standard]
max_retries = 3
initial_backoff_ms = 25
"#,
  );
  assert!(document.overview_error.is_none(), "{:?}", document.overview_error);
  let overview = document.overview.unwrap();
  assert_eq!(overview.routes.len(), 1);
  let route = &overview.routes[0];
  assert_eq!(route.target, "openai");
  assert_eq!(route.used_by, ["personal.daily", "work"]);
  assert_eq!(value(&route.fields, "Model selection"), "Provider-qualified model");
  assert_eq!(
    value(&route.fields, "Retry"),
    "Recoverable · standard (3 retries, 25 ms initial backoff)"
  );
  let work = overview.profiles.iter().find(|profile| profile.id == "work").unwrap();
  assert_eq!(value(&work.fields, "Account selection"), "work-account");
  assert_eq!(work.api_path.as_deref(), Some("/work/v1"));
  let personal = overview
    .profiles
    .iter()
    .find(|profile| profile.id == "personal.daily")
    .unwrap();
  assert_eq!(value(&personal.fields, "Account selection"), "personal-account");
  assert_eq!(personal.source.section, "profiles.\"personal.daily\"");
}

#[test]
fn original_destination_client_relay_is_proxy_only_and_has_no_pool() {
  let document = read(
    r#"schema_version = 2
[listeners.proxy]
kind = "forward_proxy"
bind = "127.0.0.1:4142"
client_auth = "none"
default_http_action = { kind = "route", profile = "transparent" }
default_connect = "reject"
[profiles.transparent]
route = "relay"
[routes.relay]
kind = "relay"
providers = ["local"]
destination = { kind = "original" }
credentials = { kind = "client" }
[providers.local]
driver = "openai"
base_url = "https://api.example.test/v1"
"#,
  );
  assert!(document.overview_error.is_none(), "{:?}", document.overview_error);
  let overview = document.overview.unwrap();
  let profile = &overview.profiles[0];
  assert!(profile.api_path.is_none());
  assert_eq!(profile.route_kind, "relay");
  assert_eq!(
    value(&profile.fields, "Account selection"),
    "Client credentials · no account pool"
  );
  assert!(!profile.fields.iter().any(|field| field.label == "Pool strategy"));
  let route = &overview.routes[0];
  assert_eq!(route.target, "Original request destination");
  assert_eq!(value(&route.fields, "Credentials"), "Client credentials");
}

#[test]
fn invalid_semantics_do_not_hide_the_editor_or_change_its_file() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("config.toml");
  let contents = "schema_version = 2\n[listeners.local]\nkind = 'llm_api'\nbind = '127.0.0.1:4141'\nclient_auth = 'none'\n[profiles.broken]\nroute = 'missing'\n";
  std::fs::write(&path, contents).unwrap();
  let document = read_workspace(&path).unwrap();
  assert!(document.overview.is_none());
  assert!(document.overview_error.as_deref().unwrap().contains("missing"));
  assert!(section_toml(&document, "profiles").contains("[profiles.broken]"));
  assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
}

#[test]
fn overview_uses_captured_bytes_when_live_files_change() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("config.toml");
  let contents = r#"schema_version = 2
[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[defaults.account_pool]
accounts = ["captured-account"]
"#;
  std::fs::write(&path, "this is not the captured file").unwrap();
  let overview = summarize(&path, contents).unwrap();
  assert_eq!(
    value(&overview.profiles[0].fields, "Account selection"),
    "captured-account"
  );
}

#[test]
fn saving_rebuilds_the_overview_and_preserves_unrelated_configuration() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("config.toml");
  std::fs::write(
    &path,
    r#"schema_version = 2
# Keep listener and service settings intact.
[listeners.local]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
[service.logging]
target = "stderr"
[profiles.work]
route = "first"
[profiles.work.account_pool]
accounts = ["before"]
[routes.first]
kind = "managed"
provider = { kind = "fixed", provider = "openai" }
model = { kind = "capability" }
operation = "preserve"
"#,
  )
  .unwrap();
  let original = read_workspace(&path).unwrap();
  assert_eq!(original.overview.as_ref().unwrap().routes[0].target, "openai");
  let saved = save_workspace(
    &path,
    &original.revision,
    vec![
      ConfigEdit {
        section: "profiles".into(),
        toml: r#"[profiles.work]
route = "second"
[profiles.work.account_pool]
accounts = ["after"]
"#
        .into(),
      },
      ConfigEdit {
        section: "routes".into(),
        toml: r#"[routes.second]
kind = "managed"
providers = ["deepseek"]
provider = { kind = "fixed", provider = "deepseek" }
model = { kind = "qualified", namespace = "provider" }
operation = "translate_compatible"
"#
        .into(),
      },
    ],
  )
  .unwrap();
  assert!(saved.overview_error.is_none());
  assert_ne!(saved.revision, original.revision);
  let overview = saved.overview.unwrap();
  assert_eq!(overview.routes.len(), 1);
  assert_eq!(overview.routes[0].id, "second");
  assert_eq!(overview.routes[0].target, "deepseek");
  assert_eq!(overview.routes[0].used_by, ["work"]);
  assert_eq!(overview.profiles[0].route_id, "second");
  assert_eq!(value(&overview.profiles[0].fields, "Account selection"), "after");
  let persisted = std::fs::read_to_string(&path).unwrap();
  assert!(persisted.contains("# Keep listener and service settings intact."));
  assert!(persisted.contains("bind = \"127.0.0.1:4141\""));
  assert!(persisted.contains("[service.logging]\ntarget = \"stderr\""));
  assert!(!persisted.contains("[routes.first]"));
}
