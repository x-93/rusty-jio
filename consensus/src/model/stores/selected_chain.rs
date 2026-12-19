//! Selected parent chain index store.

use std::sync::Arc;

use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

const HIGHEST_INDEX_KEY: &[u8] = b"highest";

/// Persistent store mapping selected-chain blue indices <-> block hashes.
#[derive(Debug)]
pub struct DbSelectedChainStore<S: KeyValueStore> {
    by_index: DbAccess<S>,
    by_hash: DbAccess<S>,
    highest: DbAccess<S>,
}

impl<S: KeyValueStore> DbSelectedChainStore<S> {
    /// Creates a new [`DbSelectedChainStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            by_index: DbAccess::new(
                Arc::clone(&store),
                DatabaseStorePrefixes::ChainHashByIndex.into(),
            ),
            by_hash: DbAccess::new(
                Arc::clone(&store),
                DatabaseStorePrefixes::ChainIndexByHash.into(),
            ),
            highest: DbAccess::new(store, DatabaseStorePrefixes::ChainHighestIndex.into()),
        }
    }

    /// Records `hash` at selected-chain `index` and updates `highest_index`.
    pub fn append(&self, index: u64, hash: Hash) -> Result<(), DbError> {
        self.by_index
            .write(&index.to_le_bytes(), &encode_borsh(&hash)?)?;
        self.by_hash.write(hash.as_ref(), &encode_borsh(&index)?)?;
        self.highest
            .write(HIGHEST_INDEX_KEY, &encode_borsh(&index)?)
    }

    /// Reads the block [`Hash`] at selected-chain `index`.
    pub fn get_by_index(&self, index: u64) -> Result<Option<Hash>, DbError> {
        let Some(raw) = self.by_index.read(&index.to_le_bytes())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Reads the selected-chain index of `hash`, if it lies on the selected chain.
    pub fn get_by_hash(&self, hash: Hash) -> Result<Option<u64>, DbError> {
        let Some(raw) = self.by_hash.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Returns the highest recorded selected-chain index.
    pub fn highest_index(&self) -> Result<Option<u64>, DbError> {
        let Some(raw) = self.highest.read(HIGHEST_INDEX_KEY)? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
