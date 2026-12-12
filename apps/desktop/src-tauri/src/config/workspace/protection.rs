use anyhow::{bail, ensure, Result};
use std::{collections::BTreeMap, ops::Range};
use toml_edit::{DocumentMut, Item, Key, TableLike, Value};

use crate::config::RoutingOverview;

const PROTECTED: &str = "<protected credential>";

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Segment {
  Key(String),
  Index(usize),
}

type PrivateValues = BTreeMap<Vec<Segment>, Value>;

pub(super) fn is_protected_text(text: &str) -> bool {
  text == PROTECTED || contains_private_url(text)
}

pub(super) fn check_draft(document: &DocumentMut) -> Result<()> {
  ensure!(
    !contains_private_url(&document.to_string()),
    "Credential-bearing URLs must be edited in the configuration file outside Tokn Gateway."
  );
  let mut copy = document.as_item().clone();
  visit_item(&mut copy, &mut Vec::new(), &mut |_, value| {
    ensure!(
      !value.as_str().is_some_and(contains_private_url),
      "Credential-bearing URLs must be edited in the configuration file outside Tokn Gateway."
    );
    Ok(())
  })
}

pub(super) fn mask_section(id: &str, document: &mut DocumentMut, from_disk: bool) -> Vec<String> {
  let mut paths = Vec::new();
  if let Some(item) = document.get_mut(id) {
    // The callback has no error path in rendering.
    let _ = visit_item(item, &mut keys(id), &mut |path, value| {
      if value.as_str().is_some_and(is_protected_text) {
        paths.push(path_label(path));
        if from_disk {
          *value = placeholder(value);
        }
      }
      Ok(())
    });
  }
  let rendered = document.to_string();
  if contains_private_url(&rendered) || rendered.matches(PROTECTED).count() > paths.len() {
    paths.push(format!("{id} (comments)"));
  }
  paths
}

pub(super) fn restore_existing(id: &str, mut original: DocumentMut, draft: &mut DocumentMut) -> Result<()> {
  let mut protected = PrivateValues::new();
  if let Some(existing) = original.get_mut(id) {
    visit_item(existing, &mut keys(id), &mut |path, value| {
      if value.as_str().is_some_and(contains_private_url) {
        protected.insert(path.to_vec(), value.clone());
        *value = placeholder(value);
      }
      Ok(())
    })?;
  }
  ensure!(
    !contains_private_url(&original.to_string()),
    "This section has credentials in its comments. Edit it in the configuration file outside Tokn Gateway."
  );

  if let Some(update) = draft.get_mut(id) {
    visit_item(update, &mut keys(id), &mut |path, value| {
      if value.as_str() == Some(PROTECTED) {
        *value = protected
          .remove(path)
          .ok_or_else(|| anyhow::anyhow!("Protected credential fields cannot be moved or copied."))?;
      }
      Ok(())
    })?;
  }

  if !protected.is_empty() {
    bail!("Protected credential fields cannot be changed or removed.");
  }
  Ok(())
}

fn keys(section: &str) -> Vec<Segment> {
  vec![Segment::Key(section.to_owned())]
}

fn path_label(path: &[Segment]) -> String {
  let mut label = String::new();
  for segment in path {
    match segment {
      Segment::Key(key) => {
        if !label.is_empty() {
          label.push('.');
        }
        label.push_str(&Key::new(key).to_string());
      }
      Segment::Index(index) => label.push_str(&format!("[{index}]")),
    }
  }
  label
}

fn placeholder(old: &Value) -> Value {
  let mut replacement = Value::from(PROTECTED);
  *replacement.decor_mut() = old.decor().clone();
  replacement
}

fn visit_item(
  item: &mut Item,
  path: &mut Vec<Segment>,
  visit: &mut impl FnMut(&[Segment], &mut Value) -> Result<()>,
) -> Result<()> {
  match item {
    Item::None => Ok(()),
    Item::Table(table) => visit_table(table, path, visit),
    Item::Value(value) => visit_value(value, path, visit),
    Item::ArrayOfTables(tables) => {
      for (index, table) in tables.iter_mut().enumerate() {
        path.push(Segment::Index(index));
        visit_table(table, path, visit)?;
        path.pop();
      }
      Ok(())
    }
  }
}

fn visit_table(
  table: &mut dyn TableLike,
  path: &mut Vec<Segment>,
  visit: &mut impl FnMut(&[Segment], &mut Value) -> Result<()>,
) -> Result<()> {
  for (key, item) in table.iter_mut() {
    path.push(Segment::Key(key.get().to_owned()));
    visit_item(item, path, visit)?;
    path.pop();
  }
  Ok(())
}

fn visit_value(
  value: &mut Value,
  path: &mut Vec<Segment>,
  visit: &mut impl FnMut(&[Segment], &mut Value) -> Result<()>,
) -> Result<()> {
  match value {
    Value::String(_) => visit(path, value),
    Value::InlineTable(table) => visit_table(table, path, visit),
    Value::Array(array) => {
      for (index, value) in array.iter_mut().enumerate() {
        path.push(Segment::Index(index));
        visit_value(value, path, visit)?;
        path.pop();
      }
      Ok(())
    }
    _ => Ok(()),
  }
}

fn boundary(character: char) -> bool {
  character.is_whitespace() || matches!(character, '"' | '<' | '>' | '\x60')
}

fn private_url_range(token: &str) -> Option<Range<usize>> {
  let (prefix, target) = token.split_once("://")?;
  let scheme = prefix
    .rsplit(|character: char| !character.is_ascii_alphanumeric() && !matches!(character, '+' | '.' | '-'))
    .next()?;
  if scheme.is_empty() {
    return None;
  }
  let start = prefix.len() - scheme.len();
  let authority = target.split(['/', '?', '#']).next()?;
  // Check the text even if URL parsing would fail: the saved document may
  // currently contain invalid configuration that the editor can repair.
  if authority.contains('@') || target.contains(['?', '#']) {
    Some(start..token.trim_end_matches('\'').len())
  } else {
    None
  }
}

fn contains_private_url(text: &str) -> bool {
  reqwest::Url::parse(text).is_ok_and(|url| {
    url.has_host()
      && (!url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some())
  }) || text.split(boundary).any(|token| private_url_range(token).is_some())
}

pub(super) fn redact_urls(text: &str) -> String {
  let mut redacted = String::with_capacity(text.len());
  for part in text.split_inclusive(boundary) {
    let token = part.trim_end_matches(boundary);
    if let Some(range) = private_url_range(token) {
      redacted.push_str(&part[..range.start]);
      redacted.push_str(PROTECTED);
      redacted.push_str(&part[range.end..]);
    } else {
      redacted.push_str(part);
    }
  }
  redacted
}

pub(super) fn redact_diagnostic(text: &str, document: &DocumentMut) -> String {
  let mut redacted = text.to_owned();
  let mut copy = document.as_item().clone();
  let _ = visit_item(&mut copy, &mut Vec::new(), &mut |path, value| {
    if let Some(text) = value.as_str() {
      let inline_secret = matches!(path.first(), Some(Segment::Key(section)) if section == "accounts" || section == "copilot")
        && matches!(path.last(), Some(Segment::Key(key)) if matches!(key.as_str(), "api_key" | "access_token" | "refresh_token" | "token" | "password"));
      if !text.is_empty() && (inline_secret || contains_private_url(text)) {
        redacted = redacted.replace(text, PROTECTED);
      }
    }
    Ok(())
  });
  redact_urls(&redacted)
}

pub(super) fn redact_overview(overview: &mut RoutingOverview) {
  for profile in &mut overview.profiles {
    profile.id = redact_urls(&profile.id);
    profile.api_path = profile.api_path.as_deref().map(redact_urls);
    profile.route_id = profile.route_id.as_deref().map(redact_urls);
    for field in &mut profile.fields {
      field.value = redact_urls(&field.value);
    }
  }
  for route in &mut overview.routes {
    route.id = redact_urls(&route.id);
    route.target = redact_urls(&route.target);
    for reference in &mut route.used_by {
      *reference = redact_urls(reference);
    }
    for field in &mut route.fields {
      field.value = redact_urls(&field.value);
    }
  }
}
