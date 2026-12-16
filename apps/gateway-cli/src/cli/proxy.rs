use anyhow::{Context, Result};
use clap::{Subcommand, ValueEnum};
use std::collections::HashSet;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tokn_policy::{ForwardProxyListenerPlan, ListenerPlan};

const DEFAULT_CLIENT_NO_PROXY: &[&str] = &["localhost", "127.0.0.1", "::1"];

#[derive(Subcommand, Debug)]
pub enum ProxyCmd {
  /// Print shell environment exports for proxy + CA trust
  Env {
    #[arg(long, value_enum, default_value_t = Shell::Sh)]
    shell: Shell,
  },
  /// Enter a shell with proxy + CA env vars set
  Shell {
    #[arg(long)]
    shell: Option<PathBuf>,
  },
  /// Run an arbitrary command with proxy + CA env vars set
  Exec {
    /// Command and arguments to run.
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
    command: Vec<String>,
  },
  /// Inspect or regenerate the local proxy CA
  #[command(subcommand)]
  Ca(CaCmd),
}

#[derive(Subcommand, Debug)]
pub enum CaCmd {
  /// Print the CA cert path
  Path,
  /// Print CA details
  Show,
  /// Regenerate the CA and overwrite existing files
  Regenerate,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub enum Shell {
  Sh,
  Fish,
  Pwsh,
  Bash,
  Zsh,
}

pub fn run(cfg_path: Option<&Path>, cmd: ProxyCmd) -> Result<()> {
  match cmd {
    ProxyCmd::Env { shell } => {
      let env = resolved_proxy_env(cfg_path)?;
      match shell {
        Shell::Sh | Shell::Bash | Shell::Zsh => print_sh(&env),
        Shell::Fish => print_fish(&env),
        Shell::Pwsh => print_pwsh(&env),
      }
      Ok(())
    }
    ProxyCmd::Shell { shell } => run_shell(resolved_proxy_env(cfg_path)?, shell.as_deref()),
    ProxyCmd::Exec { command } => run_with_proxy_env(resolved_proxy_env(cfg_path)?, &command),
    ProxyCmd::Ca(cmd) => ca(cfg_path, cmd),
  }
}

fn run_shell(env: ProxyEnv, explicit: Option<&Path>) -> Result<()> {
  let shell = detect_shell(explicit)?;
  println!("Entering proxy shell: {}", shell.path.display());
  println!("HTTPS_PROXY={}", env.get("HTTPS_PROXY").unwrap_or(""));
  println!("SSL_CERT_FILE={}", env.get("SSL_CERT_FILE").unwrap_or(""));
  println!("Type 'exit' to leave this shell.");
  let mut cmd = Command::new(&shell.path);
  cmd.envs(env.vars);
  apply_shell_arg0(&mut cmd, shell.arg0.as_deref());
  let status = cmd
    .status()
    .with_context(|| format!("launch shell {}", shell.path.display()))?;
  if !status.success() {
    anyhow::bail!("shell exited with status {status}");
  }
  Ok(())
}

fn run_with_proxy_env(env: ProxyEnv, command: &[String]) -> Result<()> {
  let (program, args) = command.split_first().context("missing command to execute")?;
  // Forwarded arguments may contain prompts or credentials.
  eprintln!("Running {program} with proxy env");
  eprintln!("HTTPS_PROXY={}", env.get("HTTPS_PROXY").unwrap_or(""));
  eprintln!("SSL_CERT_FILE={}", env.get("SSL_CERT_FILE").unwrap_or(""));

  let status = Command::new(program)
    .args(args)
    .envs(env.vars)
    .status()
    .with_context(|| format!("launch {program}"))?;
  if !status.success() {
    anyhow::bail!("{program} exited with status {status}");
  }
  Ok(())
}

fn ca(cfg_path: Option<&Path>, cmd: CaCmd) -> Result<()> {
  let config = tokn_config::load_config(cfg_path)?;
  let ca_dir = proxy_listener(&config)?
    .tls()
    .context("forward_proxy listener does not configure TLS interception")?
    .ca_dir();
  match cmd {
    CaCmd::Path => {
      let ca = tokn_router::proxy::load_or_generate_ca(ca_dir, false)?;
      println!("{}", ca.cert_path().display());
    }
    CaCmd::Show => {
      let ca = tokn_router::proxy::load_or_generate_ca(ca_dir, false)?;
      println!("cert: {}", ca.cert_path().display());
      println!("bundle: {}", ca.ensure_bundle()?.display());
      println!("key: {}", ca.key_path().display());
      println!("sha256: {}", ca.fingerprint_sha256());
    }
    CaCmd::Regenerate => {
      let ca = tokn_router::proxy::load_or_generate_ca(ca_dir, true)?;
      println!("regenerated CA at {}", ca.cert_path().display());
      println!("sha256: {}", ca.fingerprint_sha256());
    }
  }
  Ok(())
}

fn print_sh(env: &ProxyEnv) {
  for (key, value) in &env.vars {
    println!("export {key}={value}");
  }
}

fn print_fish(env: &ProxyEnv) {
  for (key, value) in &env.vars {
    println!("set -gx {key} {value}");
  }
}

fn print_pwsh(env: &ProxyEnv) {
  for (key, value) in &env.vars {
    println!("$Env:{key} = '{value}'");
  }
}

fn proxy_listener(config: &tokn_config::v2::CompiledConfig) -> Result<&ForwardProxyListenerPlan> {
  let mut listeners = config
    .gateway()
    .listeners()
    .values()
    .filter_map(|listener| match listener {
      ListenerPlan::ForwardProxy(plan) => Some(plan),
      ListenerPlan::LlmApi(_) => None,
    });
  let listener = listeners
    .next()
    .context("configure a forward_proxy listener before using this command")?;
  anyhow::ensure!(
    listeners.next().is_none(),
    "multiple forward_proxy listeners configured, expected one"
  );
  Ok(listener)
}

fn resolved_proxy_env(cfg_path: Option<&Path>) -> Result<ProxyEnv> {
  let config = tokn_config::load_config(cfg_path)?;
  let listener = proxy_listener(&config)?;
  let proxy_url = format!("http://{}", listener.bind());
  let no_proxy = client_no_proxy_value(config.service().outbound().no_proxy());
  let mut vars = vec![
    ("HTTPS_PROXY".into(), proxy_url.clone()),
    ("HTTP_PROXY".into(), proxy_url),
    ("NO_PROXY".into(), no_proxy),
  ];
  if let Some(tls) = listener.tls() {
    let ca = tokn_router::proxy::load_or_generate_ca(tls.ca_dir(), false)?;
    let cert = ca.cert_path().display().to_string();
    let bundle = ca.ensure_bundle()?.display().to_string();
    vars.extend([
      ("SSL_CERT_FILE".into(), bundle.clone()),
      ("NODE_EXTRA_CA_CERTS".into(), cert),
      ("CODEX_CA_CERTIFICATE".into(), bundle.clone()),
      ("REQUESTS_CA_BUNDLE".into(), bundle.clone()),
      ("CURL_CA_BUNDLE".into(), bundle.clone()),
      ("GIT_SSL_CAINFO".into(), bundle),
    ]);
  }
  Ok(ProxyEnv { vars })
}

fn client_no_proxy_value(configured: &[String]) -> String {
  let mut seen = HashSet::new();
  DEFAULT_CLIENT_NO_PROXY
    .iter()
    .copied()
    .map(str::to_string)
    .chain(configured.iter().map(|entry| entry.trim().to_string()))
    .filter(|entry| !entry.is_empty())
    .filter(|entry| seen.insert(entry.clone()))
    .collect::<Vec<_>>()
    .join(",")
}

#[derive(Debug)]
struct ProxyEnv {
  vars: Vec<(String, String)>,
}

impl ProxyEnv {
  fn get(&self, key: &str) -> Option<&str> {
    self.vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
  }
}

#[derive(Debug)]
struct ShellExec {
  path: PathBuf,
  arg0: Option<String>,
}

fn detect_shell(explicit: Option<&Path>) -> Result<ShellExec> {
  if let Some(path) = explicit {
    return Ok(ShellExec {
      path: path.to_path_buf(),
      arg0: shell_arg0(path),
    });
  }

  if let Some(shell) = std::env::var_os("SHELL") {
    let path = PathBuf::from(shell);
    return Ok(ShellExec {
      arg0: shell_arg0(&path),
      path,
    });
  }

  if let Some(comspec) = std::env::var_os("COMSPEC") {
    let path = PathBuf::from(comspec);
    return Ok(ShellExec {
      arg0: shell_arg0(&path),
      path,
    });
  }

  #[cfg(windows)]
  let path = PathBuf::from("cmd.exe");
  #[cfg(not(windows))]
  let path = PathBuf::from("/bin/sh");
  Ok(ShellExec {
    arg0: shell_arg0(&path),
    path,
  })
}

fn shell_arg0(path: &Path) -> Option<String> {
  path.file_name().and_then(|name| name.to_str()).map(|s| s.to_string())
}

#[cfg(unix)]
fn apply_shell_arg0(cmd: &mut Command, arg0: Option<&str>) {
  if let Some(arg0) = arg0 {
    cmd.arg0(arg0);
  }
}

#[cfg(not(unix))]
fn apply_shell_arg0(_cmd: &mut Command, _arg0: Option<&str>) {}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::cli::{Cli, Cmd};
  use clap::Parser;

  #[test]
  fn client_no_proxy_includes_configured_entries() {
    let configured = vec!["internal.local".into(), "10.0.0.0/8".into()];

    assert_eq!(
      client_no_proxy_value(&configured),
      "localhost,127.0.0.1,::1,internal.local,10.0.0.0/8"
    );
  }

  #[test]
  fn client_no_proxy_deduplicates_defaults_and_skips_empty_entries() {
    let configured = vec![
      "localhost".into(),
      " ".into(),
      "::1".into(),
      "internal.local".into(),
      "internal.local".into(),
    ];

    assert_eq!(
      client_no_proxy_value(&configured),
      "localhost,127.0.0.1,::1,internal.local"
    );
  }

  #[test]
  fn proxy_rejects_removed_agent_shortcuts() {
    for preset in ["codex", "opencode", "pi"] {
      assert!(Cli::try_parse_from(["tokn-gateway", "proxy", preset]).is_err());
      assert!(Cli::try_parse_from(["tokn-gateway", "proxy", "run", preset]).is_err());
    }
  }

  #[test]
  fn proxy_exec_rejects_empty_commands_and_keeps_arguments_out_of_errors() {
    assert!(Cli::try_parse_from(["tokn-gateway", "proxy", "exec"]).is_err());
    let env = ProxyEnv { vars: vec![] };
    let cwd = tempfile::tempdir().unwrap();
    let missing = cwd.path().join("missing").display().to_string();
    let err = run_with_proxy_env(env, &[missing, "private prompt".into()]).unwrap_err();
    assert!(err.to_string().contains("missing"));
    assert!(!err.to_string().contains("private prompt"));
  }

  fn proxy_child(test: &str) -> Result<()> {
    let env = ProxyEnv {
      vars: vec![
        ("HTTPS_PROXY".into(), "http://127.0.0.1:4142".into()),
        ("SSL_CERT_FILE".into(), "ca-bundle.crt".into()),
        ("TOKN_PROXY_TEST_CHILD".into(), "1".into()),
      ],
    };
    let command = [
      std::env::current_exe()?.display().to_string(),
      format!("cli::proxy::tests::{test}"),
      "--exact".into(),
    ];
    run_with_proxy_env(env, &command)
  }

  #[test]
  fn proxy_env_runner_sets_child_environment() {
    if std::env::var_os("TOKN_PROXY_TEST_CHILD").is_some() {
      assert_eq!(std::env::var("HTTPS_PROXY").unwrap(), "http://127.0.0.1:4142");
      assert_eq!(std::env::var("SSL_CERT_FILE").unwrap(), "ca-bundle.crt");
      return;
    }
    proxy_child("proxy_env_runner_sets_child_environment").unwrap();
  }

  #[test]
  fn proxy_env_runner_reports_failed_child_status() {
    if std::env::var_os("TOKN_PROXY_TEST_CHILD").is_some() {
      std::process::exit(7);
    }
    let err = proxy_child("proxy_env_runner_reports_failed_child_status").unwrap_err();
    assert!(err.to_string().contains("exited with status"));
  }

  #[test]
  fn proxy_requires_a_subcommand() {
    assert!(Cli::try_parse_from(["tokn-router", "proxy"]).is_err());
  }

  #[test]
  fn proxy_helpers_use_the_configured_listener_without_creating_a_ca_for_tunnels() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    std::fs::write(
      &path,
      r#"
schema_version = 2
[listeners.forward]
kind = "forward_proxy"
bind = "[::1]:4188"
client_auth = "none"
default_http_action = { kind = "reject" }
default_connect = "tunnel"
"#,
    )
    .unwrap();
    let env = resolved_proxy_env(Some(&path)).unwrap();
    assert!(env.vars.contains(&("HTTP_PROXY".into(), "http://[::1]:4188".into())));
    assert!(!env.vars.iter().any(|(name, _)| name == "SSL_CERT_FILE"));
    std::fs::write(&path, "[proxy_mode]").unwrap();
    assert!(resolved_proxy_env(Some(&path)).is_err());
    assert!(Cli::try_parse_from(["tokn-gateway", "proxy", "start"]).is_err());
  }

  #[test]
  fn proxy_exec_forwards_arbitrary_commands_and_flags() {
    for argv in [
      &["printenv", "HTTPS_PROXY"][..],
      &["pi", "--mode", "json", "--print", "two words"],
      &["npx", "-y", "some-package", "--help"],
    ] {
      let cli = Cli::try_parse_from(
        ["tokn-gateway", "proxy", "exec"]
          .into_iter()
          .chain(argv.iter().copied()),
      )
      .unwrap();
      let Cmd::Proxy(ProxyCmd::Exec { command }) = cli.cmd else {
        panic!("expected proxy exec command");
      };
      assert_eq!(command, argv);
    }
  }
}
