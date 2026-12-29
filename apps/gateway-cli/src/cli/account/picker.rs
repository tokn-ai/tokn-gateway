use super::{set_state, state_label, state_sort_key, Account, AccountState, SwitchArgs, SwitchChange};
use anyhow::{bail, Result};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::collections::BTreeMap;
use std::io::{self, IsTerminal};
use std::path::Path;
use terminal::Menu;

mod terminal;
#[cfg(test)]
mod tests;

pub(super) async fn choose(
  accounts: &mut [Account],
  args: &mut SwitchArgs,
  _config: &Path,
) -> Result<Option<Vec<SwitchChange>>> {
  if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
    bail!("account selection needs a terminal. Use --only <ID>, --all --provider <ID>, or repeated --account <ID>");
  }
  let mut picker = Picker::new(accounts, args.provider.as_deref())?;
  #[cfg(unix)]
  if !args.reload {
    match tokn_gateway::control::runtime_status(_config).await {
      Ok(status) => picker.ask_reload = status.is_some(),
      Err(err) => eprintln!("Could not check for a running gateway ({err})."),
    }
  }
  let Some(_reload) = terminal::run(&mut picker)? else {
    return Ok(None);
  };
  #[cfg(unix)]
  {
    args.reload |= _reload;
  }
  Ok(Some(picker.apply(accounts)))
}

// Keep the original store index through sorting and filtering. Never copy credentials into the menu.
struct Row {
  index: usize,
  name: String,
  original: AccountState,
  state: AccountState,
}

impl Row {
  fn label(&self) -> String {
    let checkbox = match self.state {
      AccountState::Active => "[x]",
      AccountState::Fallback => "[ ]",
      AccountState::Disabled => "[-]",
    };
    format!("{checkbox} {:8}  {}", state_label(self.state), self.name)
  }
}

struct Provider {
  name: String,
  rows: Vec<Row>,
}

impl Provider {
  fn changed(&self) -> bool {
    self.rows.iter().any(|row| row.original != row.state)
  }

  fn edit(&mut self, selected: usize, action: Action) {
    let state = self.rows[selected].state;
    match action {
      Action::Toggle => {
        self.rows[selected].state = match state {
          AccountState::Active => AccountState::Fallback,
          AccountState::Fallback | AccountState::Disabled => AccountState::Active,
        };
      }
      Action::ToggleDisabled => {
        self.rows[selected].state = match state {
          AccountState::Disabled => AccountState::Fallback,
          _ => AccountState::Disabled,
        };
      }
      Action::Only | Action::AllEnabled => {
        let tier = if action == Action::Only {
          AccountState::Fallback
        } else {
          AccountState::Active
        };
        for row in self.rows.iter_mut().filter(|row| row.state != AccountState::Disabled) {
          row.state = tier;
        }
        if action == Action::Only {
          self.rows[selected].state = AccountState::Active;
        }
      }
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
  Toggle,
  Only,
  ToggleDisabled,
  AllEnabled,
}

const ADVANCED: [Action; 3] = [Action::Only, Action::ToggleDisabled, Action::AllEnabled];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
  Providers,
  Accounts,
  Advanced { row: usize, cursor: usize },
  Reload(bool),
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
  Continue,
  Cancel,
  Save { reload: bool },
}

struct Picker {
  providers: Vec<Provider>,
  provider: usize,
  screen: Screen,
  filter: String,
  cursor: usize,
  ask_reload: bool,
}

impl Picker {
  fn new(accounts: &[Account], scope: Option<&str>) -> Result<Self> {
    if accounts.is_empty() {
      bail!("no saved accounts. Run `tokn-gateway account add` first");
    }
    let mut groups = BTreeMap::<&str, Vec<Row>>::new();
    for (index, account) in accounts.iter().enumerate() {
      if scope.is_some_and(|provider| provider != account.provider) {
        continue;
      }
      let mut name = account.id.clone();
      if let Some(label) = account.label.as_deref().filter(|s| !s.is_empty() && *s != account.id) {
        name.push_str(" · ");
        name.push_str(label);
      }
      groups.entry(&account.provider).or_default().push(Row {
        index,
        name,
        original: account.state(),
        state: account.state(),
      });
    }
    if groups.is_empty() {
      bail!("no accounts for provider '{}'", scope.unwrap_or_default());
    }
    let screen = if groups.len() == 1 {
      Screen::Accounts
    } else {
      Screen::Providers
    };
    let providers = groups
      .into_iter()
      .map(|(name, mut rows)| {
        rows.sort_by_key(|row| state_sort_key(row.state));
        Provider {
          name: name.into(),
          rows,
        }
      })
      .collect();
    Ok(Self {
      providers,
      provider: 0,
      screen,
      filter: String::new(),
      cursor: 0,
      ask_reload: false,
    })
  }

  fn current(&self) -> &Provider {
    &self.providers[self.provider]
  }

  fn apply(self, accounts: &mut [Account]) -> Vec<SwitchChange> {
    self
      .current()
      .rows
      .iter()
      .filter_map(|row| set_state(&mut accounts[row.index], row.state))
      .collect()
  }

  fn visible(&self) -> Vec<usize> {
    let filter = self.filter.to_lowercase();
    let matches = |name: &str| filter.is_empty() || name.to_lowercase().contains(&filter);
    if self.screen == Screen::Providers {
      self
        .providers
        .iter()
        .enumerate()
        .filter(|(_, p)| matches(&p.name))
        .map(|(i, _)| i)
        .collect()
    } else {
      self
        .current()
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| matches(&row.name))
        .map(|(i, _)| i)
        .collect()
    }
  }

  fn key(&mut self, key: KeyEvent) -> Step {
    if key.kind == KeyEventKind::Release {
      return Step::Continue;
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) {
      return if matches!(key.code, KeyCode::Char('c' | 'C')) {
        Step::Cancel
      } else {
        Step::Continue
      };
    }
    use KeyCode::*;
    match self.screen {
      Screen::Advanced { row, cursor } => {
        let action = match key.code {
          Esc | Tab | BackTab => None,
          Up | Down => {
            self.screen = Screen::Advanced {
              row,
              cursor: move_cursor(cursor, ADVANCED.len(), key.code),
            };
            return Step::Continue;
          }
          Enter | Char(' ') => Some(ADVANCED[cursor]),
          _ => return Step::Continue,
        };
        if let Some(action) = action {
          self.providers[self.provider].edit(row, action);
        }
        self.screen = Screen::Accounts;
        Step::Continue
      }
      Screen::Reload(reload) => {
        match key.code {
          Esc => self.screen = Screen::Accounts,
          Up | Down | Left | Right | Char(' ') => self.screen = Screen::Reload(!reload),
          Char('y' | 'Y') => self.screen = Screen::Reload(true),
          Char('n' | 'N') => self.screen = Screen::Reload(false),
          Enter => return Step::Save { reload },
          _ => {}
        }
        Step::Continue
      }
      Screen::Accounts | Screen::Providers => self.list_key(key.code),
    }
  }

  fn list_key(&mut self, key: KeyCode) -> Step {
    use KeyCode::*;
    let visible = self.visible();
    let selected = visible.get(self.cursor).copied();
    match key {
      Esc if !self.filter.is_empty() => {
        self.filter.clear();
        self.cursor = selected.unwrap_or_default();
      }
      Esc if self.screen == Screen::Accounts => {
        self.screen = Screen::Providers;
        self.cursor = self.provider;
      }
      Up | Down if !visible.is_empty() => self.cursor = move_cursor(self.cursor, visible.len(), key),
      Home => self.cursor = 0,
      End => self.cursor = visible.len().saturating_sub(1),
      Backspace => {
        self.filter.pop();
        self.cursor = 0;
      }
      Enter if self.screen == Screen::Providers => {
        if let Some(index) = selected {
          self.provider = index;
          self.screen = Screen::Accounts;
          self.filter.clear();
          self.cursor = 0;
        }
      }
      Enter if selected.is_some() => {
        if !self.ask_reload {
          return Step::Save { reload: false };
        }
        self.screen = Screen::Reload(self.current().changed());
      }
      Tab | BackTab if self.screen == Screen::Accounts => {
        if let Some(row) = selected {
          self.screen = Screen::Advanced { row, cursor: 0 };
        }
      }
      Char(' ') => {
        if let (Screen::Accounts, Some(index)) = (self.screen, selected) {
          self.providers[self.provider].edit(index, Action::Toggle);
        }
      }
      Char(c) if !c.is_control() => {
        self.filter.push(c);
        self.cursor = 0;
      }
      _ => {}
    }
    Step::Continue
  }

  fn menu(&self) -> Menu {
    let provider = self.current();
    let mut menu = match self.screen {
      Screen::Advanced { row, cursor } => {
        let row = &provider.rows[row];
        let disable = if row.state == AccountState::Disabled {
          "Enable as fallback"
        } else {
          "Disable"
        };
        return Menu {
          title: format!("Advanced · {} · {}", provider.name, row.name),
          items: vec![
            "Only this account (other enabled accounts become fallback)".into(),
            disable.into(),
            "Activate all enabled accounts".into(),
          ],
          cursor,
          help: "↑/↓ Move · Enter Select · Tab Back",
        };
      }
      Screen::Reload(reload) => {
        return Menu {
          title: if provider.changed() {
            "Reload the gateway after saving?"
          } else {
            "Selection already saved. Reload the gateway?"
          }
          .into(),
          items: vec![
            "Yes, reload all pending configuration edits".into(),
            "No, keep the gateway running as is".into(),
          ],
          cursor: usize::from(!reload),
          help: "↑/↓ or Y/N Choose · Enter Confirm",
        }
      }
      Screen::Providers => Menu {
        title: "Provider".into(),
        items: self
          .visible()
          .into_iter()
          .map(|i| {
            let p = &self.providers[i];
            if p.changed() {
              format!("{} · unsaved", p.name)
            } else {
              p.name.clone()
            }
          })
          .collect(),
        cursor: self.cursor,
        help: "↑/↓ Move · Type to filter · Enter Open",
      },
      Screen::Accounts => {
        let active = provider
          .rows
          .iter()
          .filter(|row| row.state == AccountState::Active)
          .count();
        let unsaved = if provider.changed() { " · unsaved" } else { "" };
        Menu {
          title: format!("Accounts · {} · {active} active{unsaved}", provider.name),
          items: self.visible().into_iter().map(|i| provider.rows[i].label()).collect(),
          cursor: self.cursor,
          help: "↑/↓ Move · Space Toggle · Tab Advanced · Enter Save · Type to filter",
        }
      }
    };
    if !self.filter.is_empty() {
      menu.title.push_str(&format!(" · Filter: {}", self.filter));
    }
    menu
  }
}

fn move_cursor(cursor: usize, count: usize, key: KeyCode) -> usize {
  if key == KeyCode::Up {
    (cursor + count - 1) % count
  } else {
    (cursor + 1) % count
  }
}
