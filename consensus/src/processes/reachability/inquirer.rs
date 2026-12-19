//! Reachability ancestor/descendant query interface.

use std::collections::{HashSet, VecDeque};

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::DbReachabilityStore;
use crate::processes::reachability::interval::Interval;

/// Checks if `ancestor` contains `descendant` by interval containment.
pub const fn is_dag_ancestor(ancestor: Interval, descendant: Interval) -> bool {
    ancestor.start <= descendant.start && descendant.end <= ancestor.end
}

/// Stateful reachability query helper backed by [`DbReachabilityStore`].
#[derive(Debug)]
pub struct ReachabilityInquirer<'a, S: KeyValueStore> {
    store: &'a DbReachabilityStore<S>,
}

impl<'a, S: KeyValueStore> ReachabilityInquirer<'a, S> {
    /// Creates a [`ReachabilityInquirer`] over `store`.
    pub const fn new(store: &'a DbReachabilityStore<S>) -> Self {
        Self { store }
    }

    /// Returns `true` if `ancestor` is a selected-parent chain ancestor of `descendant` in $O(1)$.
    pub fn is_chain_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> Result<bool, DbError> {
        let Some(anc_data) = self.store.get(ancestor)? else {
            return Ok(false);
        };
        let Some(desc_data) = self.store.get(descendant)? else {
            return Ok(false);
        };
        Ok(anc_data.interval.contains(desc_data.interval))
    }

    /// Returns `true` if `ancestor` is a full BlockDAG ancestor of `descendant`
    /// (via selected-parent tree containment or future covering set edges).
    pub fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> Result<bool, DbError> {
        if ancestor == descendant {
            return self.store.has(ancestor);
        }
        if self.is_chain_ancestor_of(ancestor, descendant)? {
            return Ok(true);
        }

        let Some(desc_data) = self.store.get(descendant)? else {
            return Ok(false);
        };
        let desc_interval = desc_data.interval;

        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        visited.insert(ancestor);
        queue.push_back(ancestor);

        while let Some(node) = queue.pop_front() {
            let Some(node_data) = self.store.get(node)? else {
                continue;
            };
            if node_data.interval.contains(desc_interval) {
                return Ok(true);
            }
            for &fc in &node_data.future_covering_set {
                if visited.insert(fc) {
                    queue.push_back(fc);
                }
            }
        }
        Ok(false)
    }
}
