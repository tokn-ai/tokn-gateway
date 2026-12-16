//! A link owns only its generated v2 profiles and routes. Manifests record
//! those resources so syncing or unlinking one agent preserves all others.
use crate::manifest::MigrationManifest;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
use tokn_config::v2::{self, RawConfig, RawProfile, RawRoute};
use toml_edit::{DocumentMut, Item};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Resources {
  pub profiles: BTreeMap<String, RawProfile>,
  pub routes: BTreeMap<String, RawRoute>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct GatewayProfiles {
  pub path: PathBuf,
  pub resources: Resources,
}

impl GatewayProfiles {
  pub fn matches_disk(&self) -> bool {
    v2::load_raw(&self.path).is_ok_and(|raw| self.resources.matches(&raw))
  }

  pub fn render(&self, original: &str, previous: Option<&Self>) -> Result<String> {
    let mut doc = original.parse::<DocumentMut>()?;
    let raw = v2::decode(original, &self.path)?;
    if let Some(previous) = previous {
      ensure!(
        previous.path == self.path && previous.resources.matches(&raw),
        "generated profiles or routes in {} changed after the previous link",
        self.path.display()
      );
      previous.resources.remove(&mut doc)?;
    }
    self.resources.check_available(&doc)?;
    // Keep each link together after the authored tables. Copying parsed
    // tables from another document would interleave their source positions.
    let contents = format!("{doc}\n{}", toml::to_string(&self.resources)?);
    let raw = v2::decode(&contents, &self.path)?;
    v2::compile(&raw, &self.path)?;
    ensure!(self.resources.matches(&raw), "generated profiles did not round-trip");
    Ok(contents)
  }
}

impl Resources {
  fn matches(&self, raw: &RawConfig) -> bool {
    self
      .profiles
      .iter()
      .all(|(id, profile)| raw.profiles.get(id) == Some(profile))
      && self.routes.iter().all(|(id, route)| raw.routes.get(id) == Some(route))
  }

  fn absent(&self, raw: &RawConfig) -> bool {
    self.profiles.keys().all(|id| !raw.profiles.contains_key(id))
      && self.routes.keys().all(|id| !raw.routes.contains_key(id))
  }

  fn check_available(&self, doc: &DocumentMut) -> Result<()> {
    for (group, id) in self.ids() {
      if let Some(parent) = doc.get(group) {
        let table = parent
          .as_table()
          .with_context(|| format!("agent links require a regular {group} table"))?;
        ensure!(
          !table.contains_key(id),
          "{group}.{id} already exists and is not managed by this link"
        );
      }
    }
    Ok(())
  }

  fn ids(&self) -> impl Iterator<Item = (&'static str, &str)> {
    self
      .profiles
      .keys()
      .map(|id| ("profiles", id.as_str()))
      .chain(self.routes.keys().map(|id| ("routes", id.as_str())))
  }

  fn remove(&self, doc: &mut DocumentMut) -> Result<()> {
    for (group, id) in self.ids() {
      let table = doc
        .get_mut(group)
        .and_then(Item::as_table_mut)
        .with_context(|| format!("missing managed {group} table"))?;
      ensure!(table.remove(id).is_some(), "missing managed {group}.{id}");
    }
    Ok(())
  }
}

/// Compute and validate the complete restoration before credentials or agent
/// files change. A failed sync may still have its predecessor's resources.
pub(crate) struct Restoration {
  path: PathBuf,
  original: String,
  contents: String,
}

impl Restoration {
  pub fn prepare(chain: &[(PathBuf, MigrationManifest)]) -> Result<Option<Self>> {
    let Some((_, latest)) = chain.first() else {
      return Ok(None);
    };
    let Some(current) = &latest.gateway_profiles else {
      return Ok(None);
    };
    let path = current.path.clone();
    let original = std::fs::read_to_string(&path)?;
    let raw = v2::decode(&original, &path)?;
    let pending = chain
      .get(1)
      .and_then(|(_, m)| m.gateway_profiles.as_ref())
      .filter(|previous| !latest.completed && previous.path == path);
    let resources = if current.resources.matches(&raw) {
      &current.resources
    } else if let Some(previous) = pending.filter(|previous| previous.resources.matches(&raw)) {
      &previous.resources
    } else {
      // An interrupted unlink may have removed the resources already.
      ensure!(
        current.resources.absent(&raw) && pending.is_none_or(|previous| previous.resources.absent(&raw)),
        "managed profiles or routes in {} changed after linking",
        path.display()
      );
      return Ok(None);
    };
    let mut doc = original.parse::<DocumentMut>()?;
    resources.remove(&mut doc)?;
    let contents = doc.to_string();
    v2::parse_config(&contents, &path)?;
    Ok(Some(Self {
      path,
      original,
      contents,
    }))
  }

  pub fn apply(self) -> Result<PathBuf> {
    tokn_config::replace_contents_if_unchanged(&self.path, Some(self.original.as_bytes()), self.contents.as_bytes())?;
    Ok(self.path)
  }
}
