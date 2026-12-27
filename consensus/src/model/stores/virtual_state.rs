//! Virtual processor state store.

use std::sync::{Arc, RwLock, RwLockWriteGuard};

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::access::DbAccess;
use jio_database::db::{KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::ghostdag::GhostdagData;
use crate::model::stores::{decode_borsh, encode_borsh};

const VIRTUAL_STATE_KEY: &[u8] = b"virtual-state";

/// Snapshot of the current virtual BlockDAG tip state.
#[derive(Debug, Clone, PartialEq, Eq, Default, BorshSerialize, BorshDeserialize)]
pub struct VirtualState {
    /// Current virtual parent tip hashes.
    pub parents: Vec<Hash>,
    /// Virtual DAA score.
    pub daa_score: u64,
    /// Current compact target bits.
    pub bits: u32,
    /// Virtual past median time (ms).
    pub past_median_time: u64,
    /// GHOSTDAG data for the virtual block.
    pub ghostdag_data: GhostdagData,
    /// Current QuHash UTXO set commitment.
    pub utxo_commitment: Hash,
}

/// Persistent store for the virtual BlockDAG state with a coherent in-memory cache.
///
/// Lock ordering is strictly `cache` → `access` (`store`).
#[derive(Debug)]
pub struct DbVirtualStateStore<S: KeyValueStore> {
    access: DbAccess<S>,
    cache: RwLock<Option<VirtualState>>,
}

impl<S: KeyValueStore> DbVirtualStateStore<S> {
    /// Creates a new [`DbVirtualStateStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::VirtualState.into()),
            cache: RwLock::new(None),
        }
    }

    /// Encodes and stages persisting `state` into `batch`.
    pub fn stage_set(&self, batch: &mut WriteBatch, state: &VirtualState) -> Result<(), DbError> {
        let encoded = encode_borsh(state)?;
        batch.put(self.access.prefixed_key(VIRTUAL_STATE_KEY), encoded);
        Ok(())
    }

    pub(crate) fn cache_write_lock(
        &self,
    ) -> Result<RwLockWriteGuard<'_, Option<VirtualState>>, DbError> {
        self.cache.write().map_err(|_| DbError::LockPoisoned)
    }

    /// Persists `state` and updates the cached virtual state after write success.
    pub fn set(&self, state: &VirtualState) -> Result<(), DbError> {
        let encoded = encode_borsh(state)?;
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.write(VIRTUAL_STATE_KEY, &encoded)?;
        *guard = Some(state.clone());
        Ok(())
    }

    /// Reads the stored [`VirtualState`], serving from cache when warm.
    pub fn get(&self) -> Result<Option<VirtualState>, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some(ref cached) = *guard {
                return Ok(Some(cached.clone()));
            }
        }
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        if let Some(ref cached) = *guard {
            return Ok(Some(cached.clone()));
        }
        let Some(raw) = self.access.read(VIRTUAL_STATE_KEY)? else {
            return Ok(None);
        };
        let state: VirtualState = decode_borsh(&raw)?;
        *guard = Some(state.clone());
        Ok(Some(state))
    }
}
