//! Block acceptance data store.

use std::sync::Arc;

use jio_consensus_core::acceptance_data::AcceptanceData;
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent + cached store mapping block [`Hash`] -> [`AcceptanceData`].
#[derive(Debug)]
pub struct DbAcceptanceDataStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbAcceptanceDataStore<S> {
    /// Creates a new [`DbAcceptanceDataStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::AcceptanceData.into(),
                policy,
            ),
        }
    }

    /// Stores `data` for block `hash`.
    pub fn insert(&self, hash: Hash, data: &AcceptanceData) -> Result<(), DbError> {
        self.access.write(hash.as_ref(), &encode_borsh(data)?)
    }

    /// Reads [`AcceptanceData`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<AcceptanceData>, DbError> {
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
