//! Prefixed and cached key-value store accessors.

use std::sync::{Arc, RwLock};

use crate::cache::{CachePolicy, DbCache};
use crate::db::{DbEntries, KeyValueStore, WriteBatch};
use crate::errors::DbError;
use crate::key::DbKey;

/// Prefixed store accessor wrapper around a [`KeyValueStore`].
#[derive(Debug, Clone)]
pub struct DbAccess<S: KeyValueStore> {
    store: Arc<S>,
    prefix: Vec<u8>,
}

impl<S: KeyValueStore> DbAccess<S> {
    /// Creates a prefixed accessor over `store`.
    pub fn new(store: Arc<S>, prefix: Vec<u8>) -> Self {
        Self { store, prefix }
    }

    /// Reads a key under this accessor's prefix.
    pub fn read(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
        let full = DbKey::new(&self.prefix, key);
        self.store.get(full.as_bytes())
    }

    /// Writes `value` under this accessor's prefix.
    pub fn write(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
        let full = DbKey::new(&self.prefix, key);
        self.store.put(full.as_bytes(), value)
    }

    /// Deletes a key under this accessor's prefix.
    pub fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        let full = DbKey::new(&self.prefix, key);
        self.store.delete(full.as_bytes())
    }

    /// Returns `true` if `key` exists under this accessor's prefix.
    pub fn has(&self, key: &[u8]) -> Result<bool, DbError> {
        let full = DbKey::new(&self.prefix, key);
        self.store.contains(full.as_bytes())
    }

    /// Returns the full prefixed key bytes for `key`.
    pub fn prefixed_key(&self, key: &[u8]) -> Vec<u8> {
        let mut full = Vec::with_capacity(self.prefix.len() + key.len());
        full.extend_from_slice(&self.prefix);
        full.extend_from_slice(key);
        full
    }

    /// Applies a pre-prefixed [`WriteBatch`] atomically to the underlying store.
    pub fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        self.store.write_batch(batch)
    }

    /// Scans all `(suffix_key, value)` pairs belonging to this accessor's prefix.
    pub fn scan(&self) -> Result<DbEntries, DbError> {
        let rows = self.store.prefix_scan(&self.prefix)?;
        let prefix_len = self.prefix.len();
        Ok(rows
            .into_iter()
            .map(|(k, v)| (k[prefix_len..].to_vec(), v))
            .collect())
    }
}

/// Write-through cached accessor backed by [`DbAccess`] and [`DbCache`].
#[derive(Debug)]
pub struct CachedDbAccess<S: KeyValueStore> {
    access: DbAccess<S>,
    cache: RwLock<DbCache<Vec<u8>, Vec<u8>>>,
}

impl<S: KeyValueStore> CachedDbAccess<S> {
    /// Creates a cached accessor with `prefix` and `policy`.
    pub fn new(store: Arc<S>, prefix: Vec<u8>, policy: CachePolicy) -> Self {
        Self {
            access: DbAccess::new(store, prefix),
            cache: RwLock::new(DbCache::new(policy)),
        }
    }

    /// Reads `key` from cache or falls back to the underlying store.
    pub fn read(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some(hit) = guard.get(&key.to_vec()) {
                return Ok(Some(hit));
            }
        }
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        if let Some(hit) = guard.get(&key.to_vec()) {
            return Ok(Some(hit));
        }
        let fetched = self.access.read(key)?;
        if let Some(ref val) = fetched {
            guard.insert(key.to_vec(), val.clone());
        }
        Ok(fetched)
    }

    /// Writes `value` through to the underlying store and updates the cache.
    pub fn write(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
        self.access.write(key, value)?;
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        guard.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    /// Deletes `key` from the store and evicts it from the cache.
    pub fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        self.access.delete(key)?;
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        guard.remove(&key.to_vec());
        Ok(())
    }

    /// Returns `true` if `key` exists in cache or store.
    pub fn has(&self, key: &[u8]) -> Result<bool, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if guard.get(&key.to_vec()).is_some() {
                return Ok(true);
            }
        }
        self.access.has(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::MemoryStore;

    #[test]
    fn cached_access_read_write_delete_and_prefix_isolation() {
        let store = Arc::new(MemoryStore::new());
        let a = CachedDbAccess::new(Arc::clone(&store), vec![1], CachePolicy { max_items: 2 });
        let b = DbAccess::new(Arc::clone(&store), vec![2]);

        a.write(b"k1", b"val-a").expect("write a");
        b.write(b"k1", b"val-b").expect("write b");

        assert_eq!(a.read(b"k1"), Ok(Some(b"val-a".to_vec())));
        assert_eq!(b.read(b"k1"), Ok(Some(b"val-b".to_vec())));
        assert_eq!(
            b.scan().expect("scan b"),
            vec![(b"k1".to_vec(), b"val-b".to_vec())]
        );

        a.delete(b"k1").expect("delete a");
        assert_eq!(a.has(b"k1"), Ok(false));
        assert_eq!(b.has(b"k1"), Ok(true));
    }
}
