use super::{revision, routing, RoutingOverview};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};
use toml_edit::{DocumentMut, Item, Table, Value};

mod fields;
mod protection;

const ROUTING: &[&str] = &[
  "defaults",
  "profiles",
  "model_scores",
  "routes",
  "retry_policies",
  "bindings",
  "connect_rules",
];
const SETTINGS: &[&str] = &["listeners", "providers", "service"];

#[derive(Debug, Serialize)]
pub struct ConfigDocument {
  pub(crate) config_path: String,
  pub revision: String,
  pub(crate) sections: Vec<ConfigSection>,
  pub(crate) overview: Option<RoutingOverview>,
  pub(crate) overview_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum ConfigArea {
  Routing,
  Configuration,
}

#[derive(Debug, Serialize)]
pub struct ConfigSection {
  pub(crate) id: String,
  area: ConfigArea,
  pub(crate) toml: String,
  present: bool,
  protected_paths: Vec<String>,
  fields: Vec<fields::ConfigField>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigEdit {
  pub section: String,
  pub toml: String,
}

struct Snapshot {
  contents: String,
  document: DocumentMut,
}

impl Snapshot {
  fn read(path: &Path) -> Result<Self> {
    let contents =
      std::fs::read_to_string(path).with_context(|| format!("Read configuration at {}", path.display()))?;
    let document = parse_document(&contents, "The saved configuration")?;
    tokn_config::validate_edit_schema(&document, path)?;
    Ok(Self { contents, document })
  }

  fn check_revision(&self, expected: &str) -> Result<()> {
    ensure!(
      revision(&self.contents) == expected,
      "Configuration changed on disk. Reload it before saving or applying."
    );
    Ok(())
  }

  fn view(path: &Path, contents: &str, document: &DocumentMut) -> ConfigDocument {
    let (overview, overview_error) = match routing::summarize(path, contents) {
      Ok(mut overview) => {
        protection::redact_overview(&mut overview);
        (Some(overview), None)
      }
      Err(error) => (None, Some(protection::redact_diagnostic(&error.to_string(), document))),
    };
    let sections = ROUTING
      .iter()
      .chain(SETTINGS)
      .copied()
      .map(|id| {
        // Take the authored entry from the candidate so new and removed sections
        // are displayed without a second read of the configuration path.
        make_section(id, section_document(document, id), true)
      })
      .collect();
    ConfigDocument {
      config_path: path.display().to_string(),
      revision: revision(contents),
      sections,
      overview,
      overview_error,
    }
  }

  fn candidate(&self, path: &Path, edits: Vec<ConfigEdit>) -> Result<DocumentMut> {
    let mut document = self.document.clone();
    let mut updated = BTreeSet::new();
    for ConfigEdit { section, toml } in edits {
      ensure!(
        section_area(&section).is_some(),
        "This section is not editable for the configured schema."
      );
      ensure!(
        updated.insert(section.clone()),
        "Each configuration section can be edited once per save."
      );
      let mut update = parse_section(&section, &toml)?;
      let existing = document.get(&section);
      protection::restore_existing(&section, section_document(&document, &section), &mut update)?;
      let trailing = update.trailing().as_str().unwrap_or_default().trim_end().to_string();
      match update.remove(&section) {
        Some(mut replacement) => {
          place_section(existing, &mut replacement, &trailing);
          match document.get_mut(&section) {
            Some(slot) => *slot = replacement,
            None => {
              document.insert(&section, replacement);
            }
          }
        }
        None => {
          document.remove(&section);
          if !trailing.is_empty() {
            // With no surviving section, preserve a comment-only edit at EOF.
            let tail = document.trailing().as_str().unwrap_or_default();
            document.set_trailing(format!("{tail}\n{trailing}\n"));
          }
        }
      }
    }

    let contents = document.to_string();
    tokn_config::v2::parse_config(&contents, path)
      .map_err(|error| anyhow!(protection::redact_diagnostic(&error.to_string(), &document)))?;
    Ok(document)
  }
}

pub fn read_workspace(path: &Path) -> Result<ConfigDocument> {
  let snapshot = Snapshot::read(path)?;
  Ok(Snapshot::view(path, &snapshot.contents, &snapshot.document))
}

pub(super) fn diagnostic(error: impl std::fmt::Display) -> anyhow::Error {
  anyhow!(protection::redact_urls(&error.to_string()))
}

pub fn check_workspace_revision(path: &Path, expected: &str) -> Result<()> {
  Snapshot::read(path)?.check_revision(expected)
}

pub fn validate_workspace(path: &Path, revision: &str, edits: Vec<ConfigEdit>) -> Result<()> {
  let snapshot = Snapshot::read(path)?;
  snapshot.check_revision(revision)?;
  snapshot.candidate(path, edits)?;
  Ok(())
}

pub fn save_workspace(path: &Path, revision: &str, edits: Vec<ConfigEdit>) -> Result<ConfigDocument> {
  let lock = tokn_config::lock_config_file(path)?;
  let snapshot = Snapshot::read(path)?;
  snapshot.check_revision(revision)?;
  let candidate = snapshot.candidate(path, edits)?;
  let contents = candidate.to_string();
  // Reparse before writing so ownership of comments between sections agrees
  // with the next read from disk.
  let rendered = parse_document(&contents, "The saved configuration")?;
  if contents == snapshot.contents {
    ensure!(
      std::fs::read(path)? == snapshot.contents.as_bytes(),
      "Configuration changed on disk. Reload it before saving or applying."
    );
  } else {
    lock.replace_contents_if_unchanged(Some(snapshot.contents.as_bytes()), contents.as_bytes())?;
  }
  Ok(Snapshot::view(path, &contents, &rendered))
}

fn section_area(id: &str) -> Option<ConfigArea> {
  if ROUTING.contains(&id) {
    Some(ConfigArea::Routing)
  } else if SETTINGS.contains(&id) {
    Some(ConfigArea::Configuration)
  } else {
    None
  }
}

fn parse_document(contents: &str, context: &str) -> Result<DocumentMut> {
  contents.parse().map_err(|error: toml_edit::TomlError| {
    let location = error.span().map_or_else(String::new, |span| {
      let prefix = &contents.as_bytes()[..span.start.min(contents.len())];
      let line = prefix.iter().filter(|&&byte| byte == b'\n').count() + 1;
      let column = prefix.iter().rev().take_while(|&&byte| byte != b'\n').count() + 1;
      format!(" at line {line}, column {column}")
    });
    anyhow!("{context} contains invalid TOML{location}.")
  })
}

fn parse_section(id: &str, toml: &str) -> Result<DocumentMut> {
  ensure!(
    section_area(id).is_some(),
    "This configuration section is not editable."
  );
  let document = parse_document(toml, "The section draft")?;
  ensure!(
    document.iter().all(|(key, _)| key == id),
    "A section draft can only change its own top-level table."
  );
  protection::check_draft(&document)?;
  Ok(document)
}

fn section_document(document: &DocumentMut, id: &str) -> DocumentMut {
  let mut section = DocumentMut::new();
  if let (Some(key), Some(item)) = (document.key(id), document.get(id)) {
    section.insert_formatted(key, item.clone());
  }
  section
}

fn make_section(id: &str, mut document: DocumentMut, from_disk: bool) -> ConfigSection {
  let protected_paths = protection::mask_section(id, &mut document, from_disk);
  let present = document.contains_key(id);
  let fields = if protected_paths.iter().any(|path| path.ends_with(" (comments)")) {
    Vec::new()
  } else {
    fields::section_fields(id, document.get(id))
  };
  ConfigSection {
    id: id.to_owned(),
    area: section_area(id).expect("workspace only returns editable sections"),
    toml: protection::redact_urls(&document.to_string()),
    present,
    protected_paths,
    fields,
  }
}

pub fn inspect_workspace_section(id: &str, toml: &str) -> Result<ConfigSection> {
  let document = parse_section(id, toml)?;
  Ok(make_section(id, document, false))
}

pub fn edit_workspace_field(id: &str, toml: &str, path: &[String], value: &str) -> Result<ConfigSection> {
  let mut document = parse_section(id, toml)?;
  ensure!(
    !path.is_empty() && path.iter().all(|part| !part.is_empty()),
    "Choose a configuration field."
  );
  let value = if value.trim().is_empty() {
    None
  } else {
    let scalar: Value = value
      .parse()
      .map_err(|_| anyhow!("Enter one TOML scalar for this field."))?;
    ensure!(
      !matches!(scalar, Value::Array(_) | Value::InlineTable(_)),
      "Enter one TOML scalar for this field."
    );
    ensure!(
      !scalar.as_str().is_some_and(protection::is_protected_text),
      "Credentials cannot be changed in the configuration editor."
    );
    Some(scalar)
  };
  if value.is_some() || document.contains_key(id) {
    let item = document.entry(id).or_insert(Item::Table(Table::new()));
    edit_field(item, path, value)?;
  }
  Ok(make_section(id, document, false))
}

fn edit_field(item: &mut Item, path: &[String], value: Option<Value>) -> Result<()> {
  let (key, children) = path.split_first().expect("field path was checked");
  let table = item
    .as_table_like_mut()
    .context("The parent field must be a TOML table.")?;
  if !children.is_empty() {
    if let Some(nested) = table.get_mut(key) {
      return edit_field(nested, children, value);
    }
    if value.is_none() {
      return Ok(());
    }
    table.insert(key, Item::Table(Table::new()));
    return edit_field(table.get_mut(key).expect("table was inserted"), children, value);
  }

  if let Some(current) = table.get(key) {
    let old = current
      .as_value()
      .context("This field is a table and must be edited in TOML.")?;
    ensure!(
      !matches!(old, Value::InlineTable(_) | Value::Array(_)),
      "This field has multiple values and must be edited in TOML."
    );
    if old.as_str().is_some_and(protection::is_protected_text) {
      bail!("This field contains protected credentials.");
    }
    if let Some(mut value) = value {
      *value.decor_mut() = old.decor().clone();
      *table.get_mut(key).expect("field was read") = Item::Value(value);
    } else {
      table.remove(key);
    }
  } else if let Some(value) = value {
    table.insert(key, Item::Value(value));
  }
  Ok(())
}

// toml_edit stores comments after the last setting on the draft document,
// outside the Item moved into the main configuration.
fn append_comment(decor: &mut toml_edit::Decor, trailing: &str) {
  let suffix = decor.suffix().and_then(|raw| raw.as_str()).unwrap_or_default();
  decor.set_suffix(format!("{suffix}\n{trailing}"));
}

fn place_section(existing: Option<&Item>, replacement: &mut Item, trailing: &str) {
  use toml_edit::{
    visit::{self, Visit},
    visit_mut::{self, VisitMut},
  };

  #[derive(Default)]
  struct Positions(Vec<isize>);

  impl<'doc> Visit<'doc> for Positions {
    fn visit_table(&mut self, table: &'doc Table) {
      self.0.extend(table.position());
      visit::visit_table(self, table);
    }
  }

  struct Reposition<'a> {
    from: &'a [isize],
    to: &'a [isize],
    trailing: &'a str,
  }

  impl VisitMut for Reposition<'_> {
    fn visit_table_mut(&mut self, table: &mut Table) {
      if let Some(index) = table
        .position()
        .and_then(|position| self.from.binary_search(&position).ok())
      {
        let position = self
          .to
          .get(index)
          .or_else(|| self.to.last())
          .copied()
          .unwrap_or(isize::MAX);
        table.set_position(Some(position));
        if !self.trailing.is_empty() && index + 1 == self.from.len() {
          let last = table.iter_mut().filter_map(|(_, item)| item.as_value_mut()).last();
          match last {
            Some(value) => append_comment(value.decor_mut(), self.trailing),
            None => append_comment(table.decor_mut(), self.trailing),
          }
        }
      }
      visit_mut::visit_table_mut(self, table);
    }
  }

  let mut before = Positions::default();
  if let Some(existing) = existing {
    before.visit_item(existing);
  }
  let mut after = Positions::default();
  after.visit_item(replacement);
  before.0.sort_unstable();
  after.0.sort_unstable();
  Reposition {
    from: &after.0,
    to: &before.0,
    trailing,
  }
  .visit_item_mut(replacement);
  if !trailing.is_empty() && after.0.is_empty() {
    if let Some(value) = replacement.as_value_mut() {
      append_comment(value.decor_mut(), trailing);
    }
  }
}

#[cfg(test)]
mod tests;
