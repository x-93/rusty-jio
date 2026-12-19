//! Virtual processor state store.

use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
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
    /// GHOSTDAG/DAGKNIGHT data for the virtual block.
    pub ghostdag_data: GhostdagData,
    /// Current QuHash UTXO set commitment.
    pub utxo_commitment: Hash,
}

/// Persistent store for the virtual BlockDAG state.
#[derive(Debug)]
pub struct DbVirtualStateStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbVirtualStateStore<S> {
    /// Creates a new [`DbVirtualStateStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::VirtualState.into()),
        }
    }

    /// Persists `state`.
    pub fn set(&self, state: &VirtualState) -> Result<(), DbError> {
        self.access.write(VIRTUAL_STATE_KEY, &encode_borsh(state)?)
    }

    /// Reads the stored [`VirtualState`].
    pub fn get(&self) -> Result<Option<VirtualState>, DbError> {
        let Some(raw) = self.access.read(VIRTUAL_STATE_KEY)? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
