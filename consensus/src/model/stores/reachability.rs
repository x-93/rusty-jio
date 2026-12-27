//! Reachability interval tree store.

use std::sync::{Arc, RwLock};

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::access::DbAccess;
use jio_database::cache::{CachePolicy, DbCache};
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};
use crate::processes::reachability::interval::Interval;

const REINDEX_ROOT_KEY: &[u8] = b"reindex-root";

/// Per-block reachability tree node data.
#[derive(Debug, Clone, PartialEq, Eq, Default, BorshSerialize, BorshDeserialize)]
pub struct ReachabilityData {
    /// Selected reachability tree parent (`Hash::ZERO` for root/origin).
    pub parent: Hash,
    /// Ordered reachability tree children.
    pub children: Vec<Hash>,
    /// Assigned interval in the reachability tree (`[start, end]`).
    pub interval: Interval,
    /// Tree height from origin.
    pub height: u64,
    /// Future covering set for non-tree DAG edges.
    pub future_covering_set: Vec<Hash>,
}

/// Persistent + typed-`Arc` cached store for reachability tree nodes and reindex root.
///
/// Lock ordering is strictly `nodes_cache` / `reindex_root_cache` → `store`.
#[derive(Debug)]
pub struct DbReachabilityStore<S: KeyValueStore> {
    nodes: DbAccess<S>,
    nodes_cache: RwLock<DbCache<Hash, Arc<ReachabilityData>>>,
    reindex_root: DbAccess<S>,
    reindex_root_cache: RwLock<Option<Hash>>,
    cache_reindex_root: bool,
}

impl<S: KeyValueStore> DbReachabilityStore<S> {
    /// Creates a new [`DbReachabilityStore`] over `store` with bounded typed caching governed by `policy`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            nodes: DbAccess::new(
                Arc::clone(&store),
                DatabaseStorePrefixes::Reachability.into(),
            ),
            nodes_cache: RwLock::new(DbCache::new(policy)),
            reindex_root: DbAccess::new(
                store,
                DatabaseStorePrefixes::ReachabilityReindexRoot.into(),
            ),
            reindex_root_cache: RwLock::new(None),
            cache_reindex_root: policy.max_items > 0,
        }
    }

    /// Writes [`ReachabilityData`] for `hash`, keeping the typed cache coherent with storage.
    pub fn insert(&self, hash: Hash, data: &ReachabilityData) -> Result<(), DbError> {
        let encoded = encode_borsh(data)?;
        let cached = Arc::new(data.clone());
        let mut guard = self
            .nodes_cache
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        self.nodes.write(hash.as_ref(), &encoded)?;
        guard.insert(hash, cached);
        Ok(())
    }

    /// Removes [`ReachabilityData`] for `hash` from storage and invalidates the cache entry.
    pub fn delete(&self, hash: Hash) -> Result<(), DbError> {
        let mut guard = self
            .nodes_cache
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        self.nodes.delete(hash.as_ref())?;
        guard.remove(&hash);
        Ok(())
    }

    /// Reads shared [`Arc<ReachabilityData>`] for `hash` without Borsh decoding on cache hits.
    pub fn get_data(&self, hash: Hash) -> Result<Option<Arc<ReachabilityData>>, DbError> {
        {
            let guard = self.nodes_cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some(hit) = guard.get(&hash) {
                return Ok(Some(hit));
            }
        }
        let mut guard = self
            .nodes_cache
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        if let Some(hit) = guard.get(&hash) {
            return Ok(Some(hit));
        }
        let Some(raw) = self.nodes.read(hash.as_ref())? else {
            return Ok(None);
        };
        let decoded = Arc::new(decode_borsh(&raw)?);
        guard.insert(hash, Arc::clone(&decoded));
        Ok(Some(decoded))
    }

    /// Reads [`ReachabilityData`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<ReachabilityData>, DbError> {
        Ok(self.get_data(hash)?.map(|data| (*data).clone()))
    }

    /// Returns `true` if `hash` exists in the reachability store.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        {
            let guard = self.nodes_cache.read().map_err(|_| DbError::LockPoisoned)?;
            if guard.contains_key(&hash) {
                return Ok(true);
            }
        }
        self.nodes.has(hash.as_ref())
    }

    /// Updates the current reindex root hash.
    pub fn set_reindex_root(&self, root: Hash) -> Result<(), DbError> {
        let encoded = encode_borsh(&root)?;
        let mut guard = self
            .reindex_root_cache
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        self.reindex_root.write(REINDEX_ROOT_KEY, &encoded)?;
        if self.cache_reindex_root {
            *guard = Some(root);
        }
        Ok(())
    }

    /// Reads the current reindex root hash.
    pub fn get_reindex_root(&self) -> Result<Option<Hash>, DbError> {
        if self.cache_reindex_root {
            let guard = self
                .reindex_root_cache
                .read()
                .map_err(|_| DbError::LockPoisoned)?;
            if let Some(root) = *guard {
                return Ok(Some(root));
            }
        }
        let mut guard = self
            .reindex_root_cache
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        if self.cache_reindex_root {
            if let Some(root) = *guard {
                return Ok(Some(root));
            }
        }
        let Some(raw) = self.reindex_root.read(REINDEX_ROOT_KEY)? else {
            return Ok(None);
        };
        let root: Hash = decode_borsh(&raw)?;
        if self.cache_reindex_root {
            *guard = Some(root);
        }
        Ok(Some(root))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_database::db::{DbEntries, MemoryStore, WriteBatch};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingStore {
        inner: MemoryStore,
        get_calls: AtomicUsize,
    }

    impl CountingStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                get_calls: AtomicUsize::new(0),
            }
        }

        fn gets(&self) -> usize {
            self.get_calls.load(Ordering::Relaxed)
        }
    }

    impl KeyValueStore for CountingStore {
        fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
            self.get_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.get(key)
        }

        fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
            self.inner.put(key, value)
        }

        fn delete(&self, key: &[u8]) -> Result<(), DbError> {
            self.inner.delete(key)
        }

        fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
            self.inner.contains(key)
        }

        fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
            self.inner.write_batch(batch)
        }

        fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
            self.inner.prefix_scan(prefix)
        }
    }

    #[test]
    fn reachability_typed_cache_coherence_and_zero_policy() {
        let backing = Arc::new(CountingStore::new());
        let store = DbReachabilityStore::new(Arc::clone(&backing), CachePolicy { max_items: 4 });
        let h1 = Hash::from_u64_word(1);
        let root1 = Hash::from_u64_word(10);
        let root2 = Hash::from_u64_word(20);

        let d1 = ReachabilityData {
            parent: root1,
            children: vec![Hash::from_u64_word(2)],
            interval: Interval::new(1, 100),
            height: 1,
            future_covering_set: Vec::new(),
        };
        store.insert(h1, &d1).unwrap();
        let a = store.get_data(h1).unwrap().unwrap();
        let b = store.get_data(h1).unwrap().unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(store.get(h1).unwrap(), Some(d1));
        assert_eq!(backing.gets(), 0);

        let d2 = ReachabilityData {
            parent: root2,
            children: Vec::new(),
            interval: Interval::new(1, 50),
            height: 2,
            future_covering_set: vec![root1],
        };
        store.insert(h1, &d2).unwrap();
        assert_eq!(store.get(h1).unwrap(), Some(d2));
        assert_eq!(backing.gets(), 0);

        store.delete(h1).unwrap();
        assert!(!store.has(h1).unwrap());
        assert_eq!(store.get_data(h1).unwrap(), None);
        assert_eq!(backing.gets(), 1);

        store.set_reindex_root(root1).unwrap();
        assert_eq!(store.get_reindex_root().unwrap(), Some(root1));
        store.set_reindex_root(root2).unwrap();
        assert_eq!(store.get_reindex_root().unwrap(), Some(root2));
        assert_eq!(backing.gets(), 1);

        // Zero-capacity policy disables caching cleanly while preserving persistence.
        let uncached =
            DbReachabilityStore::new(Arc::clone(&backing), CachePolicy { max_items: 0 });
        assert_eq!(uncached.get_reindex_root().unwrap(), Some(root2));
        assert_eq!(backing.gets(), 2);
        assert_eq!(uncached.get_reindex_root().unwrap(), Some(root2));
        assert_eq!(backing.gets(), 3);
    }
}
