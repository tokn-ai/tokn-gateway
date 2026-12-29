use super::*;
use crate::config::AccountTier;
use crossterm::event::KeyCode::*;

fn accounts() -> Vec<Account> {
  serde_json::from_value(serde_json::json!([
    {"id":"spare","provider":"work","tier":"fallback","label":"Team account"},
    {"id":"other","provider":"personal"},
    {"id":"retired","provider":"work","enabled":false},
    {"id":"main","provider":"work","access_token":"secret"}
  ]))
  .unwrap()
}

fn press(picker: &mut Picker, keys: &[KeyCode]) {
  for code in keys {
    assert_eq!(picker.key(KeyEvent::from(*code)), Step::Continue, "{code:?}");
  }
}

#[test]
fn checkboxes_show_every_tier_and_preserve_order_while_editing() {
  let mut accounts = accounts();
  let mut picker = Picker::new(&accounts, Some("work")).unwrap();
  assert_eq!(picker.screen, Screen::Accounts);
  assert_eq!(
    picker.menu().items,
    [
      "[x] active    main",
      "[ ] fallback  spare · Team account",
      "[-] disabled  retired"
    ]
  );
  press(&mut picker, &[Char(' '), Down, Char(' '), Down, Char(' ')]);
  assert_eq!(
    picker.menu().items,
    [
      "[ ] fallback  main",
      "[x] active    spare · Team account",
      "[x] active    retired"
    ]
  );
  assert_eq!(accounts[2].state(), AccountState::Disabled);
  assert_eq!(picker.key(Enter.into()), Step::Save { reload: false });
  assert_eq!(picker.apply(&mut accounts).len(), 3);
  assert_eq!(accounts[0].state(), AccountState::Active);
  assert_eq!(accounts[1].state(), AccountState::Active);
  assert_eq!(accounts[2].state(), AccountState::Active);
  assert_eq!(accounts[3].state(), AccountState::Fallback);
}

#[test]
fn only_respects_the_provider_and_includes_filtered_out_peers() {
  let mut accounts = accounts();
  let mut picker = Picker::new(&accounts, None).unwrap();
  assert_eq!(picker.menu().items, ["personal", "work"]);
  press(&mut picker, &[Down, Enter, Char('T'), Char('E'), Tab, Enter]);
  assert_eq!(picker.menu().items, ["[x] active    spare · Team account"]);
  press(&mut picker, &[Esc]);
  assert_eq!(picker.cursor, 1);
  assert_eq!(picker.apply(&mut accounts).len(), 2);
  assert_eq!(accounts[0].state(), AccountState::Active);
  assert_eq!(accounts[1].state(), AccountState::Active);
  assert_eq!(accounts[2].state(), AccountState::Disabled);
  assert_eq!(accounts[3].state(), AccountState::Fallback);
}

#[test]
fn disable_and_enable_are_explicit_and_all_leaves_disabled_rows_alone() {
  let mut accounts = accounts();
  let mut picker = Picker::new(&accounts, Some("work")).unwrap();
  press(&mut picker, &[Tab, Down, Enter, Tab]);
  assert_eq!(picker.menu().items[1], "Enable as fallback");
  press(&mut picker, &[Down, Enter]);
  assert_eq!(picker.current().rows[0].state, AccountState::Fallback);
  press(&mut picker, &[Down, Tab, Down, Enter, Tab, Up, Enter]);
  let changes = picker.apply(&mut accounts);
  assert_eq!(changes.len(), 1);
  assert_eq!(accounts[0].state(), AccountState::Disabled);
  assert_eq!(accounts[0].tier, AccountTier::Fallback);
  assert_eq!(accounts[2].state(), AccountState::Disabled);
  assert_eq!(accounts[3].state(), AccountState::Active);
}

#[test]
fn escape_goes_back_and_only_ctrl_c_cancels_from_every_screen() {
  let accounts = accounts();
  let mut picker = Picker::new(&accounts, Some("work")).unwrap();
  picker.ask_reload = true;
  let cancel = KeyEvent::new(Char('c'), KeyModifiers::CONTROL);
  press(&mut picker, &[Down, Char(' '), Tab]);
  assert_eq!(picker.key(cancel), Step::Cancel);
  press(&mut picker, &[Esc]);
  assert_eq!(picker.screen, Screen::Accounts);
  assert_eq!(picker.cursor, 1);
  assert_eq!(picker.key(cancel), Step::Cancel);
  press(&mut picker, &[Enter]);
  assert_eq!(picker.screen, Screen::Reload(true));
  assert_eq!(picker.key(cancel), Step::Cancel);
  press(&mut picker, &[Esc, Esc, Esc]);
  assert_eq!(picker.screen, Screen::Providers);
  assert_eq!(picker.menu().items, ["work · unsaved"]);
  assert_eq!(picker.key(cancel), Step::Cancel);
  press(&mut picker, &[Enter, Enter, Char('n')]);
  assert_eq!(picker.key(Enter.into()), Step::Save { reload: false });
  assert_eq!(picker.current().rows[1].state, AccountState::Active);
  assert_eq!(accounts[0].state(), AccountState::Fallback);
}

#[test]
fn no_search_match_cannot_toggle_or_save_and_key_release_is_ignored() {
  let mut accounts = accounts();
  let mut picker = Picker::new(&accounts, Some("work")).unwrap();
  picker.ask_reload = true;
  press(&mut picker, &[Char('z'), Up, Down, Tab, Char(' '), Enter]);
  assert!(picker.menu().items.is_empty());
  press(&mut picker, &[Esc]);
  let release = KeyEvent::new_with_kind(Char(' '), KeyModifiers::NONE, KeyEventKind::Release);
  assert_eq!(picker.key(release), Step::Continue);
  press(&mut picker, &[Enter]);
  assert_eq!(picker.screen, Screen::Reload(false));
  press(&mut picker, &[Char('y')]);
  assert_eq!(picker.key(Enter.into()), Step::Save { reload: true });
  assert!(picker.apply(&mut accounts).is_empty());
}

#[test]
fn only_the_confirmed_provider_is_saved() {
  let mut accounts = accounts();
  let mut picker = Picker::new(&accounts, None).unwrap();
  press(&mut picker, &[Enter, Char(' '), Esc, Down, Enter, End, Tab, Enter]);
  assert_eq!(picker.key(Enter.into()), Step::Save { reload: false });
  assert_eq!(picker.apply(&mut accounts).len(), 2);
  assert_eq!(accounts[1].state(), AccountState::Active);
  assert_eq!(accounts[2].state(), AccountState::Active);
  assert_eq!(accounts[3].state(), AccountState::Fallback);
}
