use super::{fragment_revision, routing, snapshot_revision, RoutingOverview};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};
use tokn_config::{files::ConfigFragments, ConfigSchema};
use toml_edit::{DocumentMut, Item, Table, Value};

mod fields;
mod protection;

const ROUTING: &[&str] = &["defaults", "profiles", "model_scores"];
const V2_ROUTING: &[&str] = &["routes", "retry_policies", "bindings", "connect_rules"];
const LEGACY_ROUTING: &[&str] = &["pool", "agents", "model_families"];
const LEGACY_SETTINGS: &[&str] = &["server", "proxy", "proxy_mode", "api_key", "logging"];
const V2_SETTINGS: &[&str] = &["listeners", "providers", "service"];

#[derive(Debug, Serialize)]
pub struct ConfigDocument {
  pub(crate) config_path: String,
  pub(crate) revision: String,
  fragment_revision: String,
  schema: &'static str,
  overlay_paths: Vec<String>,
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
pub struct ConfigEdit {
  pub(crate) section: String,
  pub(crate) toml: String,
}

struct Snapshot {
  contents: String,
  document: DocumentMut,
  schema: ConfigSchema,
  fragments: ConfigFragments,
}

impl Snapshot {
  fn read(path: &Path) -> Result<Self> {
    let contents =
      std::fs::read_to_string(path).with_context(|| format!("Read configuration at {}", path.display()))?;
    let document = parse_document(&contents, "The saved configuration")?;
    let schema = tokn_config::detect_edit_config_schema(&document, path)?;
    let fragments = ConfigFragments::read(path, schema)?;
    Ok(Self {
      contents,
      document,
      schema,
      fragments,
    })
  }

  fn section_ids(&self, document: &DocumentMut) -> Vec<&'static str> {
    let mut ids = ROUTING.to_vec();
    match self.schema {
      ConfigSchema::V2 => {
        ids.extend(V2_ROUTING);
        ids.extend(V2_SETTINGS);
      }
      ConfigSchema::Legacy => {
        ids.extend(LEGACY_ROUTING);
        ids.extend(LEGACY_SETTINGS);
        ids.push(if document.contains_key("usage") { "usage" } else { "db" });
        if document.contains_key("usage") && document.contains_key("db") {
          ids.push("db");
        }
      }
    }
    ids
  }

  fn check_revision(&self, expected: &str) -> Result<()> {
    ensure!(
      snapshot_revision(&self.contents, &self.fragments) == expected,
      "Configuration changed on disk. Reload it before saving or applying."
    );
    Ok(())
  }

  fn view(&self, path: &Path, contents: &str, document: &DocumentMut) -> ConfigDocument {
    let (overview, overview_error) = match routing::summarize(path, contents, document, &self.fragments, self.schema) {
      Ok(mut overview) => {
        protection::redact_overview(&mut overview);
        (Some(overview), None)
      }
      Err(error) => (None, Some(protection::redact_diagnostic(&error.to_string(), document))),
    };
    let sections = self
      .section_ids(document)
      .into_iter()
      .map(|id| {
        // Take the authored entry from the candidate so new and removed sections
        // are displayed without a second read of the configuration path.
        make_section(id, section_document(document, id), true)
      })
      .collect();
    ConfigDocument {
      config_path: path.display().to_string(),
      revision: snapshot_revision(contents, &self.fragments),
      fragment_revision: fragment_revision(&self.fragments),
      schema: match self.schema {
        ConfigSchema::V2 => "v2",
        ConfigSchema::Legacy => "legacy",
      },
      overlay_paths: self
        .fragments
        .iter()
        .map(|(path, _)| path.display().to_string())
        .collect(),
      sections,
      overview,
      overview_error,
    }
  }

  fn candidate(&self, path: &Path, edits: Vec<ConfigEdit>) -> Result<DocumentMut> {
    let allowed = self.section_ids(&self.document);
    let mut document = self.document.clone();
    let mut updated = BTreeSet::new();
    for ConfigEdit { section, toml } in edits {
      ensure!(
        allowed.contains(&section.as_str()),
        "This section is not editable for the configured schema."
      );
      ensure!(
        updated.insert(section.clone()),
        "Each configuration section can be edited once per save."
      );
      let mut update = parse_section(&section, &toml)?;
      let existing = document.get(&section);
      protection::restore_existing(&section, section_document(&document, &section), &mut update)?;
      match update.remove(&section) {
        Some(mut replacement) => {
          place_section(existing, &mut replacement);
          match document.get_mut(&section) {
            Some(slot) => *slot = replacement,
            None => {
              document.insert(&section, replacement);
            }
          }
        }
        None => {
          document.remove(&section);
        }
      }
    }

    let contents = document.to_string();
    match self.schema {
      ConfigSchema::V2 => {
        tokn_config::v2::parse_config(&contents, path)
          .map_err(|error| anyhow!(protection::redact_diagnostic(&error.to_string(), &document)))?;
      }
      ConfigSchema::Legacy => {
        self
          .fragments
          .parse_legacy(&contents)
          .map_err(|error| anyhow!(protection::redact_diagnostic(&error.to_string(), &document)))?;
      }
    }
    Ok(document)
  }
}

pub fn read_workspace(path: &Path) -> Result<ConfigDocument> {
  let snapshot = Snapshot::read(path)?;
  Ok(snapshot.view(path, &snapshot.contents, &snapshot.document))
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
  let current_fragments = ConfigFragments::read(path, snapshot.schema)?;
  ensure!(
    snapshot_revision(&snapshot.contents, &current_fragments) == revision,
    "Configuration fragments changed during validation. Reload before saving."
  );
  if contents == snapshot.contents {
    ensure!(
      std::fs::read(path)? == snapshot.contents.as_bytes(),
      "Configuration changed on disk. Reload it before saving or applying."
    );
  } else {
    lock.replace_contents_if_unchanged(Some(snapshot.contents.as_bytes()), contents.as_bytes())?;
  }
  Ok(snapshot.view(path, &contents, &candidate))
}

fn section_area(id: &str) -> Option<ConfigArea> {
  if ROUTING.contains(&id) || V2_ROUTING.contains(&id) || LEGACY_ROUTING.contains(&id) {
    Some(ConfigArea::Routing)
  } else if V2_SETTINGS.contains(&id) || LEGACY_SETTINGS.contains(&id) || matches!(id, "db" | "usage") {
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

fn place_section(existing: Option<&Item>, replacement: &mut Item) {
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
  }
  .visit_item_mut(replacement);
}

#[cfg(test)]
mod tests;
