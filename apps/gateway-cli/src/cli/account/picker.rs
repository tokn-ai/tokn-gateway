use super::{state_label, state_sort_key, Account, AccountState, SwitchArgs};
use anyhow::{bail, Result};
use inquire::{error::InquireResult, validator::MinLengthValidator, InquireError, MultiSelect, Select};
use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::io::{self, IsTerminal};

fn answer<T>(result: InquireResult<T>) -> Result<Option<T>> {
  match result {
    Ok(value) => Ok(Some(value)),
    Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => {
      eprintln!("Cancelled. No changes saved.");
      Ok(None)
    }
    Err(err) => Err(err.into()),
  }
}

enum Choice<'a> {
  One(&'a Account),
  All { includes_disabled: bool },
  Several,
}

impl Display for Choice<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::One(account) => {
        write!(f, "{} [{}]", account.id, state_label(account.state()))?;
        if let Some(label) = account.label.as_deref().filter(|s| !s.is_empty() && *s != account.id) {
          write!(f, " · {label}")?;
        }
        Ok(())
      }
      Self::All {
        includes_disabled: true,
      } => f.write_str("All accounts (including disabled)"),
      Self::All { .. } => f.write_str("All enabled accounts"),
      Self::Several => f.write_str("Choose multiple accounts…"),
    }
  }
}

fn choices<'a>(members: &[&'a Account]) -> Vec<Choice<'a>> {
  let includes_disabled = members.iter().any(|a| !a.enabled);
  let mut choices: Vec<_> = members.iter().copied().map(Choice::One).collect();
  if members.len() > 1 {
    choices.push(Choice::All { includes_disabled });
  }
  if members.len() > 2 {
    choices.push(Choice::Several);
  }
  choices
}

fn choose_several(members: &[&Account], active: usize) -> Result<Option<Vec<String>>> {
  let labels = members.iter().map(|a| Choice::One(a).to_string()).collect();
  let selected: Vec<_> = (0..active).collect();
  let result = MultiSelect::new("Active accounts", labels)
    .with_default(&selected)
    .with_help_message("Space to toggle · Enter to select · Esc to cancel")
    .with_validator(MinLengthValidator::new(1).with_message("Choose at least one active account"))
    .with_formatter(&|items| {
      items
        .iter()
        .map(|i| members[i.index].id.as_str())
        .collect::<Vec<_>>()
        .join(", ")
    })
    .raw_prompt();
  Ok(answer(result)?.map(|items| items.into_iter().map(|i| members[i.index].id.clone()).collect()))
}

fn providers<'a>(accounts: &'a [Account], args: &SwitchArgs) -> Result<BTreeMap<&'a str, Vec<&'a Account>>> {
  if accounts.is_empty() {
    bail!("no saved accounts. Run `tokn-gateway account add` first");
  }
  if let Some(provider) = &args.provider {
    if !accounts.iter().any(|a| &a.provider == provider) {
      bail!("no accounts for provider '{provider}'");
    }
  }
  let mut groups = BTreeMap::<&str, Vec<&Account>>::new();
  for account in accounts {
    if args.provider.as_ref().is_some_and(|p| p != &account.provider) {
      continue;
    }
    if account.enabled || args.include_disabled {
      groups.entry(&account.provider).or_default().push(account);
    }
  }
  if groups.is_empty() {
    bail!("all matching accounts are disabled. Use --include-disabled to show them");
  }
  Ok(groups)
}

pub(super) fn choose(accounts: &[Account], mut args: SwitchArgs) -> Result<Option<SwitchArgs>> {
  if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
    bail!("account selection needs a terminal. Use --only <ID>, --all --provider <ID>, or repeated --account <ID>");
  }
  let mut groups = providers(accounts, &args)?;
  let (provider, mut members) = if groups.len() == 1 {
    groups.pop_first().expect("one provider")
  } else {
    let ids = groups.keys().copied().collect();
    let Some(provider) = answer(Select::new("Provider", ids).prompt())? else {
      return Ok(None);
    };
    groups.remove_entry(provider).expect("selected provider")
  };

  members.sort_by_key(|a| state_sort_key(a.state()));
  let active = members.iter().take_while(|a| a.state() == AccountState::Active).count();
  let options = choices(&members);
  // With several active accounts, Enter should preserve the current set.
  let cursor = if active > 1 { options.len() - 1 } else { 0 };
  let prompt = format!("Active account for {provider}");
  let result = Select::new(&prompt, options)
    .with_starting_cursor(cursor)
    .with_help_message("Type to filter · ↑/↓ to move · Enter to select · Esc to cancel")
    .with_formatter(&|choice| match choice.value {
      Choice::One(account) => account.id.clone(),
      _ => choice.to_string(),
    })
    .prompt();
  let Some(choice) = answer(result)? else {
    return Ok(None);
  };
  match choice {
    Choice::One(account) => {
      args.only = Some(account.id.clone());
    }
    Choice::Several => {
      let Some(ids) = choose_several(&members, active)? else {
        return Ok(None);
      };
      args.account_multi = ids;
    }
    Choice::All { .. } => {
      args.provider = Some(provider.to_owned());
      args.all = true;
    }
  }
  // A single or multiple selection may only re-enable the accounts it names.
  args.include_disabled = args.all && args.include_disabled;
  Ok(Some(args))
}

#[cfg(unix)]
pub(super) async fn choose_reload(config: &std::path::Path, changed: bool) -> Result<Option<bool>> {
  match tokn_gateway::control::runtime_status(config).await {
    Ok(Some(_)) => answer(
      inquire::Confirm::new(if changed {
        "Reload the gateway after saving?"
      } else {
        "Selection already saved. Reload the gateway?"
      })
      .with_default(changed)
      .with_help_message("Reload applies all pending configuration edits · Esc to cancel")
      .prompt(),
    ),
    Ok(None) => Ok(Some(false)),
    Err(err) => {
      eprintln!("Could not check for a running gateway ({err}).");
      Ok(Some(false))
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn accounts() -> Vec<Account> {
    serde_json::from_value(serde_json::json!([
      {"id":"primary", "provider":"work", "access_token":"secret", "label":"Main"},
      {"id":"backup", "provider":"work", "tier":"fallback"},
      {"id":"retired", "provider":"work", "enabled":false},
      {"id":"other", "provider":"personal"}
    ]))
    .unwrap()
  }

  #[test]
  fn picker_groups_saved_providers_and_shows_safe_current_tiers() {
    let accounts = accounts();
    let groups = providers(&accounts, &SwitchArgs::default()).unwrap();
    assert_eq!(groups.keys().copied().collect::<Vec<_>>(), ["personal", "work"]);
    assert_eq!(choices(&groups["personal"]).len(), 1);
    let rows = choices(&groups["work"]);
    assert_eq!(
      rows.iter().map(ToString::to_string).collect::<Vec<_>>(),
      ["primary [active] · Main", "backup [fallback]", "All enabled accounts"]
    );
  }

  #[test]
  fn picker_scopes_disabled_accounts_and_offers_subsets_for_larger_groups() {
    let accounts = accounts();
    let mut args = SwitchArgs {
      provider: Some("work".into()),
      ..Default::default()
    };
    assert!(providers(&accounts[2..], &args).is_err());
    args.include_disabled = true;
    let groups = providers(&accounts, &args).unwrap();
    assert_eq!(groups.len(), 1);
    let rows = choices(&groups["work"]);
    assert_eq!(rows[2].to_string(), "retired [disabled]");
    assert!(matches!(
      rows[3],
      Choice::All {
        includes_disabled: true
      }
    ));
    assert!(matches!(rows[4], Choice::Several));
  }

  #[test]
  fn cancellation_is_distinct_from_a_failed_terminal() {
    for err in [InquireError::OperationCanceled, InquireError::OperationInterrupted] {
      assert_eq!(answer::<bool>(Err(err)).unwrap(), None);
    }
    assert!(answer::<bool>(Err(InquireError::NotTTY)).is_err());
  }
}
