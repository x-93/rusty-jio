//! Active DAG tips store.

use std::sync::{Arc, RwLock};

use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

const TIPS_KEY: &[u8] = b"tips";
/// Upper bound on cached active tips to keep peak RAM bounded.
const MAX_CACHED_TIPS: usize = 16_384;

/// Persistent store tracking current unreferenced DAG tip block hashes with a bounded in-memory cache.
///
/// Lock ordering is strictly `cache` → `access` (`store`).
#[derive(Debug)]
pub struct DbTipsStore<S: KeyValueStore> {
    access: DbAccess<S>,
    cache: RwLock<Option<Vec<Hash>>>,
}

impl<S: KeyValueStore> DbTipsStore<S> {
    /// Creates a new [`DbTipsStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::Tips.into()),
            cache: RwLock::new(None),
        }
    }

    /// Returns the current tip hashes, serving from cache when warm.
    pub fn get(&self) -> Result<Vec<Hash>, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        if let Some(ref cached) = *guard {
            return Ok(cached.clone());
        }
        let tips: Vec<Hash> = match self.access.read(TIPS_KEY)? {
            Some(raw) => decode_borsh(&raw)?,
            None => Vec::new(),
        };
        if tips.len() <= MAX_CACHED_TIPS {
            *guard = Some(tips.clone());
        }
        Ok(tips)
    }

    /// Replaces the current tip set and updates the in-memory cache.
    pub fn set(&self, tips: &[Hash]) -> Result<(), DbError> {
        let next = tips.to_vec();
        let encoded = encode_borsh(&next)?;
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.write(TIPS_KEY, &encoded)?;
        if next.len() <= MAX_CACHED_TIPS {
            *guard = Some(next);
        } else {
            *guard = None;
        }
        Ok(())
    }

    /// Updates tips when `new_block` referencing `parents` is added.
    pub fn add_tip(&self, new_block: Hash, parents: &[Hash]) -> Result<Vec<Hash>, DbError> {
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        let mut tips = match guard.as_deref() {
            Some(cached) => cached.to_vec(),
            None => match self.access.read(TIPS_KEY)? {
                Some(raw) => decode_borsh(&raw)?,
                None => Vec::new(),
            },
        };
        let before_len = tips.len();
        tips.retain(|t| !parents.contains(t));
        let removed_any = tips.len() != before_len;
        let added = if !tips.contains(&new_block) {
            tips.push(new_block);
            true
        } else {
            false
        };
        if removed_any || added {
            let encoded = encode_borsh(&tips)?;
            self.access.write(TIPS_KEY, &encoded)?;
        }
        if tips.len() <= MAX_CACHED_TIPS {
            *guard = Some(tips.clone());
        } else {
            *guard = None;
        }
        Ok(tips)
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
        put_calls: AtomicUsize,
    }

    impl CountingStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                get_calls: AtomicUsize::new(0),
                put_calls: AtomicUsize::new(0),
            }
        }

        fn gets(&self) -> usize {
            self.get_calls.load(Ordering::Relaxed)
        }

        fn puts(&self) -> usize {
            self.put_calls.load(Ordering::Relaxed)
        }
    }

    impl KeyValueStore for CountingStore {
        fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
            self.get_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.get(key)
        }

        fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
            self.put_calls.fetch_add(1, Ordering::Relaxed);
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
    fn tips_cache_avoids_rereads_and_stays_consistent() {
        let backing = Arc::new(CountingStore::new());
        let tips = DbTipsStore::new(Arc::clone(&backing));
        let h1 = Hash::from_u64_word(1);
        let h2 = Hash::from_u64_word(2);
        let h3 = Hash::from_u64_word(3);

        // First read populates cache from backing store once.
        assert!(tips.get().unwrap().is_empty());
        assert_eq!(backing.gets(), 1);
        assert!(tips.get().unwrap().is_empty());
        assert_eq!(backing.gets(), 1);

        tips.set(&[h1]).unwrap();
        assert_eq!(tips.get().unwrap(), vec![h1]);
        assert_eq!(backing.gets(), 1);
        assert_eq!(backing.puts(), 1);

        // add_tip uses warm cache without reading backing store again.
        assert_eq!(tips.add_tip(h2, &[]).unwrap(), vec![h1, h2]);
        assert_eq!(tips.add_tip(h3, &[h1, h2]).unwrap(), vec![h3]);
        assert_eq!(backing.gets(), 1);
        assert_eq!(backing.puts(), 3);

        // Re-adding an existing tip with no spent parents skips redundant write.
        assert_eq!(tips.add_tip(h3, &[]).unwrap(), vec![h3]);
        assert_eq!(backing.puts(), 3);

        // Fresh store instance observes persisted tips.
        let reloaded = DbTipsStore::new(Arc::clone(&backing));
        assert_eq!(reloaded.get().unwrap(), vec![h3]);
        assert_eq!(backing.gets(), 2);
    }
}
