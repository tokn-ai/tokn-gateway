use std::collections::VecDeque;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 64;

/// Short-lived cache for adjacent reads from one day's request store.
/// Only verified objects enter this cache. Writers and archive verification
/// always reconstruct objects directly from storage.
#[derive(Default)]
pub struct BodyReadCache {
  entries: VecDeque<Entry>,
  bytes: usize,
}

struct Entry {
  hash: [u8; 32],
  depth: usize,
  bytes: Box<[u8]>,
}

impl BodyReadCache {
  pub(crate) fn get(&self, hash: &[u8; 32], depth: usize, size: usize) -> Option<Vec<u8>> {
    self
      .entries
      .iter()
      .rev()
      .find(|entry| &entry.hash == hash && entry.depth == depth && entry.bytes.len() == size)
      .map(|entry| entry.bytes.to_vec())
  }

  pub(crate) fn insert(&mut self, hash: [u8; 32], depth: usize, bytes: &[u8]) {
    if bytes.len() > MAX_BYTES {
      return;
    }
    while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes.len() > MAX_BYTES {
      let Some(oldest) = self.entries.pop_front() else { break };
      self.bytes -= oldest.bytes.len();
    }
    self.bytes += bytes.len();
    self.entries.push_back(Entry {
      hash,
      depth,
      bytes: bytes.into(),
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn cache_checks_metadata_and_evicts_oldest_objects_within_both_limits() {
    let mut cache = BodyReadCache::default();
    for i in 0..=MAX_ENTRIES as u8 {
      cache.insert([i; 32], 1, &[i]);
    }
    assert_eq!(cache.get(&[0; 32], 1, 1), None);
    assert_eq!(cache.get(&[1; 32], 1, 1), Some(vec![1]));
    assert_eq!(cache.get(&[1; 32], 0, 1), None);
    assert_eq!(cache.get(&[1; 32], 1, 2), None);
    let chunk = vec![0; MAX_BYTES / 4];
    for i in 1..=5 {
      cache.insert([i; 32], 2, &chunk);
    }
    assert_eq!(cache.get(&[1; 32], 2, chunk.len()), None);
    assert_eq!(cache.bytes, MAX_BYTES);
    assert_eq!(cache.entries.len(), 4);
  }
}
