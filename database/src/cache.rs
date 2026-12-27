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
        if self.map.remove(key).is_some() {
            self.order.retain(|k| k != key);
        }
    }

    /// Returns `true` if `key` is currently present in the cache.
    pub fn contains_key(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    /// Returns the number of cached entries.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Returns `true` if the cache contains no entries.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Clears all cached entries.
    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_cache_eviction_remove_and_zero_policy() {
        let mut disabled = DbCache::new(CachePolicy { max_items: 0 });
        disabled.insert(1u32, "a");
        assert!(disabled.is_empty());
        assert_eq!(disabled.get(&1), None);

        let mut cache = DbCache::new(CachePolicy { max_items: 2 });
        cache.insert(1u32, "one");
        cache.insert(2u32, "two");
        assert_eq!(cache.len(), 2);
        assert!(cache.contains_key(&1));

        // Removing an absent key is a no-op; removing an existing key frees a slot.
        cache.remove(&99);
        assert_eq!(cache.len(), 2);
        cache.remove(&1);
        assert_eq!(cache.len(), 1);
        assert!(!cache.contains_key(&1));

        cache.insert(3u32, "three");
        assert_eq!(cache.get(&2), Some("two"));
        assert_eq!(cache.get(&3), Some("three"));

        // Inserting a fourth item evicts the oldest remaining item (2).
        cache.insert(4u32, "four");
        assert_eq!(cache.get(&2), None);
        assert_eq!(cache.get(&4), Some("four"));
    }
}
