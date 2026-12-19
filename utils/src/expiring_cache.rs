//! Bounded TTL-aware in-memory cache primitives.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::time::{Duration, Instant};

/// Default maximum entries retained by [`ExpiringCache`].
pub const DEFAULT_MAX_ENTRIES: usize = 10_000;

/// Bounded TTL-aware key-value cache.
#[derive(Debug)]
pub struct ExpiringCache<K, V> {
    entries: HashMap<K, (V, Instant)>,
    order: VecDeque<K>,
    ttl: Duration,
    max_entries: usize,
}

impl<K: Eq + Hash + Clone, V> ExpiringCache<K, V> {
    /// Creates an [`ExpiringCache`] with `ttl` and [`DEFAULT_MAX_ENTRIES`].
    pub fn new(ttl: Duration) -> Self {
        Self::with_capacity(ttl, DEFAULT_MAX_ENTRIES)
    }

    /// Creates an [`ExpiringCache`] with explicit `ttl` and `max_entries` cap.
    pub fn with_capacity(ttl: Duration, max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            ttl,
            max_entries,
        }
    }

    /// Inserts a key/value pair stamped at `Instant::now()`, purging expired entries
    /// and evicting the oldest entry if the capacity bound is reached.
    pub fn insert(&mut self, key: K, value: V) {
        if self.max_entries == 0 {
            return;
        }
        let now = Instant::now();
        if self.entries.len() >= self.max_entries && !self.entries.contains_key(&key) {
            self.purge_expired(now);
            while self.entries.len() >= self.max_entries {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                self.entries.remove(&oldest);
            }
        }
        let is_new = !self.entries.contains_key(&key);
        self.entries.insert(key.clone(), (value, now + self.ttl));
        if is_new {
            self.order.push_back(key);
        }
    }

    /// Retrieves a value if present and unexpired.
    pub fn get(&self, key: &K) -> Option<&V> {
        let now = Instant::now();
        self.entries
            .get(key)
            .and_then(|(v, exp)| (*exp > now).then_some(v))
    }

    /// Returns the number of stored entries (including not-yet-purged expired entries).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn purge_expired(&mut self, now: Instant) {
        self.entries.retain(|_, (_, exp)| *exp > now);
        self.order.retain(|k| self.entries.contains_key(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_capacity_bound() {
        let mut cache = ExpiringCache::with_capacity(Duration::from_secs(60), 2);
        cache.insert("a", 1);
        cache.insert("b", 2);
        cache.insert("c", 3);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(&"a"), None);
        assert_eq!(cache.get(&"c"), Some(&3));
    }
}
