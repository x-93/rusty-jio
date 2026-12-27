//! Per-block UTXO diff store.

use std::sync::{Arc, RwLock, RwLockWriteGuard};

use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::access::DbAccess;
use jio_database::cache::{CachePolicy, DbCache};
use jio_database::db::{KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent + typed-`Arc` cached store mapping block [`Hash`] -> [`UtxoDiff`].
///
/// Lock ordering is strictly `cache` → `access` (`store`).
#[derive(Debug)]
pub struct DbUtxoDiffsStore<S: KeyValueStore> {
    access: DbAccess<S>,
    cache: RwLock<DbCache<Hash, Arc<UtxoDiff>>>,
}

impl<S: KeyValueStore> DbUtxoDiffsStore<S> {
    /// Creates a new [`DbUtxoDiffsStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::UtxoDiffs.into()),
            cache: RwLock::new(DbCache::new(policy)),
        }
    }

    /// Encodes and stages an insertion of `diff` for `hash` into `batch`, returning
    /// the `Arc<UtxoDiff>` to place into the cache after `batch` commits.
    pub fn stage_insert(
        &self,
        batch: &mut WriteBatch,
        hash: Hash,
        diff: &UtxoDiff,
    ) -> Result<Arc<UtxoDiff>, DbError> {
        let encoded = encode_borsh(diff)?;
        batch.put(self.access.prefixed_key(hash.as_ref()), encoded);
        Ok(Arc::new(diff.clone()))
    }

    /// Stages a deletion of `hash` into `batch`.
    pub fn stage_delete(&self, batch: &mut WriteBatch, hash: Hash) {
        batch.delete(self.access.prefixed_key(hash.as_ref()));
    }

    pub(crate) fn cache_write_lock(
        &self,
    ) -> Result<RwLockWriteGuard<'_, DbCache<Hash, Arc<UtxoDiff>>>, DbError> {
        self.cache.write().map_err(|_| DbError::LockPoisoned)
    }

    /// Inserts `diff` for block `hash`, keeping the typed cache coherent with storage.
    pub fn insert(&self, hash: Hash, diff: &UtxoDiff) -> Result<(), DbError> {
        let encoded = encode_borsh(diff)?;
        let cached = Arc::new(diff.clone());
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.write(hash.as_ref(), &encoded)?;
        guard.insert(hash, cached);
        Ok(())
    }

    /// Deletes the diff for `hash` from storage and invalidates the cache entry.
    pub fn delete(&self, hash: Hash) -> Result<(), DbError> {
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.delete(hash.as_ref())?;
        guard.remove(&hash);
        Ok(())
    }

    /// Reads shared [`Arc<UtxoDiff>`] for `hash` without Borsh decoding on cache hits.
    pub fn get_arc(&self, hash: Hash) -> Result<Option<Arc<UtxoDiff>>, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some(hit) = guard.get(&hash) {
                return Ok(Some(hit));
            }
        }
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        if let Some(hit) = guard.get(&hash) {
            return Ok(Some(hit));
        }
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        let decoded = Arc::new(decode_borsh(&raw)?);
        guard.insert(hash, Arc::clone(&decoded));
        Ok(Some(decoded))
    }

    /// Reads [`UtxoDiff`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<UtxoDiff>, DbError> {
        Ok(self.get_arc(hash)?.map(|diff| (*diff).clone()))
    }
}
