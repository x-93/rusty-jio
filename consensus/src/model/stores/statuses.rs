//! Block validation status store.

use std::sync::Arc;

use jio_consensus_core::blockstatus::BlockStatus;
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent + cached store mapping block [`Hash`] -> [`BlockStatus`].
#[derive(Debug)]
pub struct DbStatusesStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbStatusesStore<S> {
    /// Creates a new [`DbStatusesStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(store, DatabaseStorePrefixes::Statuses.into(), policy),
        }
    }

    /// Reads the [`BlockStatus`] for `hash`, if recorded.
    pub fn get(&self, hash: Hash) -> Result<Option<BlockStatus>, DbError> {
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Records `status` for `hash`.
    pub fn set(&self, hash: Hash, status: BlockStatus) -> Result<(), DbError> {
        self.access.write(hash.as_ref(), &encode_borsh(&status)?)
    }

    /// Returns `true` if `hash` has a recorded status.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.access.has(hash.as_ref())
    }
}
