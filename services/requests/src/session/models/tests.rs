use super::*;
use crate::v2::PreparedExecution;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use tokn_core::content::MediaKind;
use tokn_core::generation::ReasoningEffort;
use tokn_core::provider::{self, AuthKind, ModelCache, ModelInfo, ProviderInfo, RequestCtx};
use tokn_core::Endpoint;

struct Probe {
  info: ProviderInfo,
  enumerations: AtomicUsize,
  calls: AtomicUsize,
  responses: AtomicBool,
  change_during_build: AtomicBool,
}

impl Probe {
  fn new() -> Arc<Self> {
    Arc::new(Self {
      info: ProviderInfo {
        id: "probe".into(),
        aliases: &[],
        display_name: "Probe",
        upstream_url: String::new(),
        auth_kind: AuthKind::StaticApiKey,
        default_models: Vec::new(),
        default_endpoints: &[],
        model_cache: Arc::new(ModelCache::default()),
      },
      enumerations: AtomicUsize::new(0),
      calls: AtomicUsize::new(0),
      responses: AtomicBool::new(true),
      change_during_build: AtomicBool::new(false),
    })
  }
}

#[async_trait::async_trait]
impl Provider for Probe {
  fn id(&self) -> &str {
    "probe"
  }
  fn info(&self) -> &ProviderInfo {
    &self.info
  }

  fn model_info(&self, _id: &str) -> Option<ModelInfo> {
    self.enumerations.fetch_add(1, Ordering::SeqCst);
    if self.change_during_build.swap(false, Ordering::SeqCst) {
      self.info.model_cache.set(HashSet::from(["replacement".into()]));
    }
    None
  }

  fn reasoning_efforts(&self, model: &str) -> Option<Vec<ReasoningEffort>> {
    self.info.model_cache.reasoning_efforts(model)
  }

  fn has_endpoint(&self, _model: &str, endpoint: Endpoint) -> bool {
    self.calls.fetch_add(1, Ordering::SeqCst);
    endpoint == Endpoint::Responses && self.responses.load(Ordering::SeqCst)
  }

  async fn list_models(&self, _: &reqwest::Client) -> provider::Result<Value> {
    unreachable!()
  }
  async fn chat(&self, _: RequestCtx<'_>) -> provider::Result<reqwest::Response> {
    unreachable!()
  }
}

#[test]
fn concurrent_readers_build_once_and_endpoint_rules_are_live() {
  let provider = Probe::new();
  let models = ModelSource::live(provider.clone());
  let cache = &provider.info.model_cache;
  let ids = (0..64).map(|i| format!("model-{i}")).collect::<HashSet<_>>();
  cache.set(ids.clone());
  let start = Barrier::new(8);
  std::thread::scope(|scope| {
    for _ in 0..8 {
      scope.spawn(|| {
        start.wait();
        for _ in 0..50 {
          assert_eq!(models.snapshot().entries.len(), 64);
        }
      });
    }
  });
  cache.set(ids);
  let before = models.snapshot();
  assert_eq!(provider.enumerations.load(Ordering::SeqCst), 64);
  assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
  assert_eq!(before.endpoint("model-2", Endpoint::Responses), Some(true));
  provider.responses.store(false, Ordering::SeqCst);
  assert_eq!(models.snapshot().endpoint("model-2", Endpoint::Responses), Some(false));
  assert_eq!(models.snapshot().endpoint("unknown", Endpoint::Responses), None);
  assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
  cache.set_models(&[json!({"id":"model-2", "supported_reasoning_levels":[{"effort":"high"}]})]);
  let after = models.snapshot();
  assert_eq!(after.entries.len(), 1);
  assert_eq!(
    after.entries["model-2"].reasoning_efforts,
    Some(vec![ReasoningEffort::High])
  );
  assert_eq!(before.entries.len(), 64);
  assert_eq!(provider.enumerations.load(Ordering::SeqCst), 65);
  cache.set(HashSet::new());
  assert!(models.snapshot().entries.is_empty());
}

#[test]
fn publication_during_a_build_discards_the_stale_inventory() {
  let provider = Probe::new();
  provider.info.model_cache.set(HashSet::from(["old".into()]));
  provider.change_during_build.store(true, Ordering::SeqCst);
  let models = ModelSource::live(provider.clone());
  let snapshot = models.snapshot();
  assert!(snapshot.entries.contains_key("replacement"));
  assert!(!snapshot.entries.contains_key("old"));
  assert!(Arc::ptr_eq(&snapshot, &models.snapshot()));
  assert_eq!(provider.enumerations.load(Ordering::SeqCst), 2);
}

fn execution() -> PreparedExecution {
  let config = serde_json::from_value(json!({
    "schema_version":2, "defaults":{},
    "providers":{
      "one":{"driver":"openai","base_url":"https://example.invalid/v1"},
      "two":{"driver":"openai","base_url":"https://example.invalid/v1"}
    }
  }))
  .unwrap();
  let rules = tokn_config::v2::compile_execution(&config).unwrap();
  let accounts = [("z", "one"), ("a", "two"), ("b", "one")]
    .map(|(id, provider)| serde_json::from_value(json!({"id": id,"provider":provider,"api_key":"test"})).unwrap());
  PreparedExecution::new(rules, &accounts).unwrap()
}

#[test]
fn bindings_share_a_provider_snapshot_without_crossing_targets_or_generations() {
  let prepared = execution();
  let provider = prepared
    .providers()
    .binding(&tokn_policy::ProviderId::new("one").unwrap(), "z")
    .unwrap();
  let mut model = provider.driver().info().default_models[0].clone();
  model.id = "image-input".into();
  model.capabilities.input.image = true;
  let cache = provider.driver().info().model_cache.clone();
  cache.set_catalogue(vec![model.clone()]);
  let state = prepared.into_execution();
  let [z, a, b] = state.bindings.as_slice() else {
    panic!("expected three linked bindings")
  };
  let before = z.model_snapshot();
  assert!(Arc::ptr_eq(&before, &b.model_snapshot()));
  assert!(before.entries["image-input"]
    .input_modalities
    .as_ref()
    .unwrap()
    .contains(&MediaKind::Image));
  let unrelated = a.model_snapshot();
  assert!(!unrelated.entries.contains_key("image-input"));
  model.capabilities.input.image = false;
  cache.set_catalogue(vec![model]);
  let after = b.model_snapshot();
  assert!(!Arc::ptr_eq(&before, &after));
  assert!(Arc::ptr_eq(&after, &z.model_snapshot()));
  assert!(!after.entries["image-input"]
    .input_modalities
    .as_ref()
    .unwrap()
    .contains(&MediaKind::Image));
  assert!(Arc::ptr_eq(&unrelated, &a.model_snapshot()));
  let other = execution().into_execution();
  assert!(!other.bindings[0].model_snapshot().entries.contains_key("image-input"));
  cache.set_catalogue(Vec::new());
  assert!(z.model_snapshot().entries.is_empty());
}
