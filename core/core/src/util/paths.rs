use std::path::PathBuf;

pub const TOKN_DIR: &str = ".tokn";
pub const ROUTER_DIR: &str = "router";
pub const ROUTER_HOME_ENV: &str = "TOKN_ROUTER_HOME";

pub fn router_home() -> Option<PathBuf> {
  if let Some(path) = std::env::var_os(ROUTER_HOME_ENV).map(PathBuf::from) {
    return path.is_absolute().then_some(path);
  }
  directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(TOKN_DIR).join(ROUTER_DIR))
}

pub fn config_dir() -> Option<PathBuf> {
  router_home()
}

pub fn data_dir() -> Option<PathBuf> {
  router_home()
}

pub fn cache_dir() -> Option<PathBuf> {
  router_home().map(|dir| dir.join("cache"))
}
