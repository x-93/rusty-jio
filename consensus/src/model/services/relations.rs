//! DAG relations service wrapper for consensus pipeline stages.

use std::sync::Arc;

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::relations::DbRelationsStore;

/// Thread-safe query service over [`DbRelationsStore`].
#[derive(Debug)]
pub struct RelationsService<S: KeyValueStore> {
    store: Arc<DbRelationsStore<S>>,
}

impl<S: KeyValueStore> Clone for RelationsService<S> {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
        }
    }
}

impl<S: KeyValueStore> RelationsService<S> {
    /// Creates a new [`RelationsService`] backed by `store`.
    pub fn new(store: Arc<DbRelationsStore<S>>) -> Self {
        Self { store }
    }

    /// Returns direct parent hashes for `hash`.
    pub fn get_parents(&self, hash: Hash) -> Result<Vec<Hash>, DbError> {
        self.store.get_parents(hash)
    }

    /// Returns direct child hashes for `hash`.
    pub fn get_children(&self, hash: Hash) -> Result<Vec<Hash>, DbError> {
        self.store.get_children(hash)
    }
}
