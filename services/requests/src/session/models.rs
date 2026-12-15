//! Immutable model snapshots for injected and provider-backed sessions.
//!
//! Bindings for a configured provider share one live inventory in this
//! generation. Injected inventories can still be replaced per binding.

#[cfg(feature = "std")]
use super::{ModelCapabilities, SmolStr};
use super::{ModelInventory, Shared};
#[cfg(feature = "std")]
use tokn_core::provider::Provider;

#[derive(Clone)]
pub(super) enum ModelSource {
  Supplied(Shared<ModelSnapshot>),
  #[cfg(feature = "std")]
  Live(Shared<LiveModels>),
}

impl ModelSource {
  pub(super) fn supplied(entries: ModelInventory) -> Self {
    Self::Supplied(Shared::new(ModelSnapshot {
      entries,
      #[cfg(feature = "std")]
      provider: None,
    }))
  }

  #[cfg(feature = "std")]
  pub(super) fn live(provider: Shared<dyn Provider>) -> Self {
    Self::Live(Shared::new(LiveModels {
      provider,
      current: arc_swap::ArcSwapOption::empty(),
      rebuild: std::sync::Mutex::new(()),
    }))
  }

  #[cfg(all(test, feature = "std"))]
  pub(super) fn snapshot(&self) -> Shared<ModelSnapshot> {
    match self {
      Self::Supplied(snapshot) => snapshot.clone(),
      Self::Live(live) => live.snapshot(),
    }
  }
}

pub(super) struct ModelSnapshot {
  pub entries: ModelInventory,
  #[cfg(feature = "std")]
  provider: Option<Shared<dyn Provider>>,
}

impl ModelSnapshot {
  /// Some drivers resolve endpoint rules against independently refreshed
  /// metadata. Ask for this model only, preserving the native fallback for
  /// unknown models and explicit endpoint lists for injected callers.
  pub(super) fn endpoint(&self, model: &str, endpoint: tokn_core::Endpoint) -> Option<bool> {
    let capabilities = self.entries.get(model)?;
    #[cfg(feature = "std")]
    if let Some(provider) = &self.provider {
      return Some(provider.has_endpoint(model, endpoint));
    }
    capabilities
      .endpoints
      .as_ref()
      .map(|endpoints| endpoints.contains(&endpoint))
  }
}

#[cfg(feature = "std")]
struct Published {
  revision: u64,
  snapshot: Shared<ModelSnapshot>,
}

#[cfg(feature = "std")]
pub(super) struct LiveModels {
  provider: Shared<dyn Provider>,
  current: arc_swap::ArcSwapOption<Published>,
  rebuild: std::sync::Mutex<()>,
}

#[cfg(feature = "std")]
impl LiveModels {
  pub(super) fn snapshot(&self) -> Shared<ModelSnapshot> {
    let cache = &self.provider.info().model_cache;
    if let Some(current) = self.current.load().as_ref() {
      if current.revision == cache.revision() {
        return current.snapshot.clone();
      }
    }
    // Only a cold or changed provider takes this lock. Recheck after another
    // reader finishes, and never publish a mix of two upstream revisions.
    let _guard = self.rebuild.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
      let revision = cache.revision();
      if let Some(current) = self.current.load().as_ref() {
        if current.revision == revision {
          return current.snapshot.clone();
        }
      }
      let entries = inventory(self.provider.as_ref());
      if cache.revision() != revision {
        continue;
      }
      let snapshot = Shared::new(ModelSnapshot {
        entries,
        provider: Some(self.provider.clone()),
      });
      self.current.store(Some(Shared::new(Published {
        revision,
        snapshot: snapshot.clone(),
      })));
      return snapshot;
    }
  }
}

#[cfg(feature = "std")]
fn inventory(provider: &dyn Provider) -> ModelInventory {
  use std::collections::BTreeSet;
  let info = provider.info();
  let catalogue = info.model_cache.catalogue_models();
  let mut ids: BTreeSet<_> = catalogue
    .as_deref()
    .unwrap_or(&info.default_models)
    .iter()
    .map(|model| SmolStr::new(&model.id))
    .collect();
  ids.extend(
    info
      .model_cache
      .snapshot()
      .unwrap_or_default()
      .into_iter()
      .map(SmolStr::from),
  );
  ids
    .into_iter()
    .map(|id| {
      let model = provider.model_info(&id);
      let reasoning_efforts = provider.reasoning_efforts(&id);
      let reasoning_supported = if reasoning_efforts.as_ref().is_some_and(|values| !values.is_empty()) {
        Some(true)
      } else {
        model.as_ref().map(|model| model.capabilities.reasoning)
      };
      let capabilities = ModelCapabilities {
        endpoints: None,
        reasoning_efforts,
        reasoning_supported,
        input_modalities: model.as_ref().map(|model| media_modalities(&model.capabilities.input)),
        output_modalities: model.as_ref().map(|model| media_modalities(&model.capabilities.output)),
      };
      (id, capabilities)
    })
    .collect()
}

#[cfg(feature = "std")]
fn media_modalities(modalities: &tokn_core::provider::Modalities) -> Vec<tokn_core::content::MediaKind> {
  use tokn_core::content::MediaKind;
  [
    (modalities.text, MediaKind::Text),
    (modalities.image, MediaKind::Image),
    (modalities.audio, MediaKind::Audio),
    (modalities.video, MediaKind::Video),
    (modalities.pdf, MediaKind::Document),
  ]
  .into_iter()
  .filter_map(|(supported, kind)| supported.then_some(kind))
  .collect()
}

#[cfg(all(test, feature = "std"))]
mod tests;
