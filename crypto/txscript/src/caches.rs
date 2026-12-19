//! Compact 32-byte keyed signature verification cache.

use std::collections::{HashSet, VecDeque};
use std::sync::RwLock;

use jio_hashes::{Hash, HasherBase, TransactionSigningHash};

/// Bounded signature verification cache keyed by 32-byte [`Hash`] commitments
/// rather than storing multi-KB PQ signatures as map keys.
#[derive(Debug)]
pub struct SigCache {
    capacity: usize,
    entries: RwLock<(HashSet<Hash>, VecDeque<Hash>)>,
}

impl Default for SigCache {
    fn default() -> Self {
        Self::new(10_000)
    }
}

impl SigCache {
    /// Creates a [`SigCache`] retaining up to `capacity` verified keys.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: RwLock::new((HashSet::new(), VecDeque::new())),
        }
    }

    /// Computes a compact 32-byte cache key for a verified signature evaluation.
    pub fn compute_key(tx_id: &Hash, input_index: u32, sighash: &Hash, pubkey_hash: &Hash) -> Hash {
        let mut hasher = TransactionSigningHash::new();
        hasher
            .update(tx_id)
            .update(input_index.to_le_bytes())
            .update(sighash)
            .update(pubkey_hash);
        hasher.finalize()
    }

    /// Returns `true` if `key` is present in the cache.
    pub fn contains(&self, key: &Hash) -> bool {
        self.entries
            .read()
            .map(|guard| guard.0.contains(key))
            .unwrap_or(false)
    }

    /// Inserts a verified cache `key`, evicting the oldest entry if full.
    pub fn insert(&self, key: Hash) {
        if self.capacity == 0 {
            return;
        }
        if let Ok(mut guard) = self.entries.write() {
            if guard.0.contains(&key) {
                return;
            }
            if guard.1.len() >= self.capacity
                && let Some(oldest) = guard.1.pop_front()
            {
                guard.0.remove(&oldest);
            }
            guard.0.insert(key);
            guard.1.push_back(key);
        }
    }
}
