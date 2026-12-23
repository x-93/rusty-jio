//! Reachability service wrapper for consensus pipeline stages.

use std::sync::Arc;

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::ReachabilityInquirer;

/// Thread-safe read/query service over [`DbReachabilityStore`].
#[derive(Debug, Clone)]
pub struct ReachabilityService<S: KeyValueStore> {
    store: Arc<DbReachabilityStore<S>>,
}

impl<S: KeyValueStore> ReachabilityService<S> {
    /// Creates a new [`ReachabilityService`] backed by `store`.
    pub fn new(store: Arc<DbReachabilityStore<S>>) -> Self {
        Self { store }
    }

    /// Returns stored [`ReachabilityData`] for `hash`.
    pub fn get_data(&self, hash: Hash) -> Result<Option<ReachabilityData>, DbError> {
        self.store.get(hash)
    }

    /// Returns `true` if `ancestor` is a selected-chain ancestor of `descendant`.
    pub fn is_chain_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> Result<bool, DbError> {
        ReachabilityInquirer::new(&*self.store).is_chain_ancestor_of(ancestor, descendant)
    }

    /// Returns `true` if `ancestor` is a DAG ancestor of `descendant`.
    pub fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> Result<bool, DbError> {
        ReachabilityInquirer::new(&*self.store).is_dag_ancestor_of(ancestor, descendant)
    }
}
