//! Reachability service wrapper for consensus pipeline stages.

use std::sync::Arc;

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::ReachabilityInquirer;

/// Read/query trait for DAG reachability checks.
pub trait ReachabilityService {
    /// Returns `true` if `ancestor` is a DAG ancestor of `descendant`.
    fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> bool;
}

/// Thread-safe read/query service over [`DbReachabilityStore`].
#[derive(Debug)]
pub struct DbReachabilityService<S: KeyValueStore> {
    store: Arc<DbReachabilityStore<S>>,
}

impl<S: KeyValueStore> Clone for DbReachabilityService<S> {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
        }
    }
}

impl<S: KeyValueStore> DbReachabilityService<S> {
    /// Creates a new [`DbReachabilityService`] backed by `store`.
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

impl<S: KeyValueStore> ReachabilityService for DbReachabilityService<S> {
    fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> bool {
        ReachabilityInquirer::new(&*self.store)
            .is_dag_ancestor_of(ancestor, descendant)
            .unwrap_or(false)
    }
}

impl<S: KeyValueStore> ReachabilityService for &DbReachabilityStore<S> {
    fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> bool {
        ReachabilityInquirer::new(*self)
            .is_dag_ancestor_of(ancestor, descendant)
            .unwrap_or(false)
    }
}

impl<S: KeyValueStore> ReachabilityService for Arc<DbReachabilityStore<S>> {
    fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> bool {
        ReachabilityInquirer::new(&**self)
            .is_dag_ancestor_of(ancestor, descendant)
            .unwrap_or(false)
    }
}
