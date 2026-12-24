//! Cache policy and bounded in-memory cache primitives.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

/// Cache sizing policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePolicy {
    /// Maximum number of cached entries (`0` disables caching).
    pub max_items: usize,
}

impl Default for CachePolicy {
    fn default() -> Self {
        Self { max_items: 4_096 }
    }
}

/// Bounded in-memory key-value cache with FIFO eviction on capacity overflow.
#[derive(Debug)]
pub struct DbCache<K: Eq + Hash + Clone, V: Clone> {
    policy: CachePolicy,
    map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K: Eq + Hash + Clone, V: Clone> DbCache<K, V> {
    /// Creates an empty [`DbCache`] governed by `policy`.
    pub fn new(policy: CachePolicy) -> Self {
        Self {
            policy,
            map: HashMap::with_capacity(policy.max_items.min(1_024)),
            order: VecDeque::with_capacity(policy.max_items.min(1_024)),
        }
    }

    /// Returns a cloned value for `key`, if cached.
    pub fn get(&self, key: &K) -> Option<V> {
        self.map.get(key).cloned()
    }

    /// Inserts `key` and `value`, evicting the oldest entry if at capacity.
    pub fn insert(&mut self, key: K, value: V) {
        if self.policy.max_items == 0 {
            return;
        }
        if let Entry::Occupied(mut e) = self.map.entry(key.clone()) {
            e.insert(value);
            return;
        }
        while self.map.len() >= self.policy.max_items {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    /// Removes `key` from the cache.
    pub fn remove(&mut self, key: &K) {
        self.map.remove(key);
        self.order.retain(|k| k != key);
    }

    /// Clears all cached entries.
    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}
