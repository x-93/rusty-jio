//! Block validation status service wrapper for consensus pipeline stages.

use std::sync::Arc;

use jio_consensus_core::blockstatus::BlockStatus;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::statuses::DbStatusesStore;

/// Thread-safe query/update service over [`DbStatusesStore`].
#[derive(Debug)]
pub struct StatusesService<S: KeyValueStore> {
    store: Arc<DbStatusesStore<S>>,
}

impl<S: KeyValueStore> Clone for StatusesService<S> {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
        }
    }
}

impl<S: KeyValueStore> StatusesService<S> {
    /// Creates a new [`StatusesService`] backed by `store`.
    pub fn new(store: Arc<DbStatusesStore<S>>) -> Self {
        Self { store }
    }

    /// Reads the [`BlockStatus`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<BlockStatus>, DbError> {
        self.store.get(hash)
    }

    /// Records `status` for `hash`.
    pub fn set(&self, hash: Hash, status: BlockStatus) -> Result<(), DbError> {
        self.store.set(hash, status)
    }

    /// Returns `true` if `hash` has a recorded status.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.store.has(hash)
    }
}
