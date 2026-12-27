//! Block UTXO QuHash commitments store.

use std::sync::{Arc, RwLock, RwLockWriteGuard};

use jio_database::access::DbAccess;
use jio_database::cache::{CachePolicy, DbCache};
use jio_database::db::{KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Store for per-block QuHash/LtHash UTXO commitments with a bounded typed cache.
///
/// Lock ordering is strictly `cache` → `access` (`store`).
#[derive(Debug)]
pub struct DbUtxoMultisetsStore<S: KeyValueStore> {
    access: DbAccess<S>,
    cache: RwLock<DbCache<Hash, Hash>>,
}

impl<S: KeyValueStore> DbUtxoMultisetsStore<S> {
    /// Creates a new [`DbUtxoMultisetsStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::UtxoMultisets.into()),
            cache: RwLock::new(DbCache::new(policy)),
        }
    }

    /// Encodes and stages a commitment insertion for `hash` into `batch`.
    pub fn stage_insert(
        &self,
        batch: &mut WriteBatch,
        hash: Hash,
        commitment: Hash,
    ) -> Result<(), DbError> {
        let encoded = encode_borsh(&commitment)?;
        batch.put(self.access.prefixed_key(hash.as_ref()), encoded);
        Ok(())
    }

    /// Stages a commitment deletion for `hash` into `batch`.
    pub fn stage_delete(&self, batch: &mut WriteBatch, hash: Hash) {
        batch.delete(self.access.prefixed_key(hash.as_ref()));
    }

    pub(crate) fn cache_write_lock(
        &self,
    ) -> Result<RwLockWriteGuard<'_, DbCache<Hash, Hash>>, DbError> {
        self.cache.write().map_err(|_| DbError::LockPoisoned)
    }

    /// Stores the QuHash/LtHash `commitment` for block `hash`, keeping the cache coherent.
    pub fn insert(&self, hash: Hash, commitment: Hash) -> Result<(), DbError> {
        let encoded = encode_borsh(&commitment)?;
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.write(hash.as_ref(), &encoded)?;
        guard.insert(hash, commitment);
        Ok(())
    }

    /// Removes the commitment for `hash` from storage and invalidates the cache entry.
    pub fn delete(&self, hash: Hash) -> Result<(), DbError> {
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.delete(hash.as_ref())?;
        guard.remove(&hash);
        Ok(())
    }

    /// Reads the QuHash/LtHash commitment for block `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<Hash>, DbError> {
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
        let decoded: Hash = decode_borsh(&raw)?;
        guard.insert(hash, decoded);
        Ok(Some(decoded))
    }
}
