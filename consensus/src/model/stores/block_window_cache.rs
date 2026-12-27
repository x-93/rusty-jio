//! Bounded/TTL thread-safe in-memory cache of DAA/past-median-time block windows.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use jio_hashes::Hash;
use jio_utils::expiring_cache::{DEFAULT_MAX_ENTRIES, ExpiringCache};

use crate::processes::ghostdag::ordering::SortableBlock;

/// Min-heap of [`SortableBlock`] ordered by ascending `blue_work`.
pub type BlockWindowHeap = BinaryHeap<Reverse<SortableBlock>>;

/// Thread-safe, TTL-aware, capacity-bounded cache mapping block [`Hash`] -> window hashes.
#[derive(Debug)]
pub struct BlockWindowCache {
    cache: RwLock<ExpiringCache<Hash, Arc<[Hash]>>>,
    max_items: usize,
}

impl BlockWindowCache {
    /// Creates a [`BlockWindowCache`] with `ttl` and [`DEFAULT_MAX_ENTRIES`] bound.
    pub fn new(ttl: Duration) -> Self {
        Self::with_capacity(ttl, DEFAULT_MAX_ENTRIES)
    }

    /// Creates a [`BlockWindowCache`] with explicit `ttl` and `max_items` capacity cap.
    pub fn with_capacity(ttl: Duration, max_items: usize) -> Self {
        Self {
            cache: RwLock::new(ExpiringCache::with_capacity(ttl, max_items)),
            max_items,
        }
    }

    /// Returns the configured maximum number of cached windows.
    pub const fn max_items(&self) -> usize {
        self.max_items
    }

    /// Inserts `window` for `block_hash`, evicting oldest/expired entries at capacity.
    ///
    /// If the internal lock is poisoned, insertion degrades cleanly to a no-op.
    pub fn insert(&self, block_hash: Hash, window: Vec<Hash>) {
        if let Ok(mut guard) = self.cache.write() {
            guard.insert(block_hash, Arc::from(window));
        }
    }

    /// Returns a shared slice of window hashes if present and unexpired.
    ///
    /// If the internal lock is poisoned, lookup degrades cleanly to `None`.
    pub fn get(&self, block_hash: &Hash) -> Option<Arc<[Hash]>> {
        let guard = self.cache.read().ok()?;
        guard.get(block_hash).cloned()
    }

    /// Returns the number of stored entries (including not-yet-purged expired entries).
    pub fn len(&self) -> usize {
        self.cache.read().map(|g| g.len()).unwrap_or(0)
    }

    /// Returns `true` when no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_window_cache_bounds_eviction_and_zero_capacity() {
        let h1 = Hash::from_u64_word(1);
        let h2 = Hash::from_u64_word(2);
        let h3 = Hash::from_u64_word(3);

        let disabled = BlockWindowCache::with_capacity(Duration::from_secs(60), 0);
        assert_eq!(disabled.max_items(), 0);
        disabled.insert(h1, vec![h2]);
        assert!(disabled.is_empty());
        assert!(disabled.get(&h1).is_none());

        let cache = BlockWindowCache::with_capacity(Duration::from_secs(60), 2);
        cache.insert(h1, vec![h1]);
        cache.insert(h2, vec![h2]);
        assert_eq!(cache.len(), 2);

        let a = cache.get(&h1).unwrap();
        let b = cache.get(&h1).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(a.as_ref(), &[h1]);

        // Inserting a third entry evicts the oldest entry (h1) to enforce max_items = 2.
        cache.insert(h3, vec![h3]);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&h1).is_none());
        assert_eq!(cache.get(&h2).unwrap().as_ref(), &[h2]);
        assert_eq!(cache.get(&h3).unwrap().as_ref(), &[h3]);
    }
}
