#![cfg(feature = "std")]

use std::fs;
use tokn_config::{edit_primary_in_place, load_config, v2};

const CONFIG: &str = r#"
schema_version = 2
[defaults]
[listeners.api]
kind = "llm_api"
bind = "127.0.0.1:4141"
client_auth = "none"
"#;

#[test]
fn gateway_and_sdk_require_v2_before_reading_overlays_or_credentials() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("config.toml");
  fs::create_dir(dir.path().join("config.d")).unwrap();
  fs::write(dir.path().join("config.d/invalid.toml"), [0xff]).unwrap();
  for input in ["", "[server]\nport=4141", "[[accounts]]\nprovider='openai'\nid='one'"] {
    fs::write(&path, input).unwrap();
    for error in [
      load_config(Some(&path)).unwrap_err().to_string(),
      v2::load_execution_config(&path).unwrap_err().to_string(),
      edit_primary_in_place(&path, |_| panic!("unversioned input reached the editor"))
        .unwrap_err()
        .to_string(),
    ] {
      assert!(error.contains("schema_version = 2"), "{error}");
      assert!(error.contains("migrate-v2"), "{error}");
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), input);
    assert!(!dir.path().join("auth.yaml").exists());
  }
}

#[test]
fn only_the_primary_v2_document_contributes_to_gateway_and_sdk_settings() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("work.toml");
  fs::write(dir.path().join("work.d"), "a file where a directory would be").unwrap();
  fs::write(&path, CONFIG).unwrap();
  let gateway = load_config(Some(&path)).unwrap();
  let execution = v2::load_execution_config(&path).unwrap();
  assert_eq!(gateway.gateway().profiles().len(), 1);
  assert_eq!(execution.into_parts().0.profiles().len(), 1);
  assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
}

#[test]
fn missing_file_never_starts_a_gateway_from_implicit_defaults() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("config.toml");
  assert!(load_config(Some(&path)).is_err());
  assert!(edit_primary_in_place(&path, |_| panic!("missing file reached the editor")).is_err());
  assert!(!path.exists());
}
