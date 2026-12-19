//! Reachability tree insertion, interval allocation, and future covering set maintenance.

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::ReachabilityInquirer;
use crate::processes::reachability::interval::Interval;
use crate::processes::reachability::reindex::reindex_intervals;

/// Initial interval span allocated to the DAG origin/genesis root.
pub const INITIAL_INTERVAL_END: u64 = 1_u64 << 60;

/// Default child interval allocation chunk before reindexing is required.
const DEFAULT_CHILD_ALLOCATION: u64 = 1_u64 << 32;

/// Manages reachability tree mutations over a [`DbReachabilityStore`].
#[derive(Debug)]
pub struct ReachabilityTree<'a, S: KeyValueStore> {
    store: &'a DbReachabilityStore<S>,
}

impl<'a, S: KeyValueStore> ReachabilityTree<'a, S> {
    /// Wraps `store` for reachability tree operations.
    pub const fn new(store: &'a DbReachabilityStore<S>) -> Self {
        Self { store }
    }

    /// Initializes the origin/genesis reachability root if not already present.
    pub fn init_origin(&self, origin: Hash) -> Result<(), DbError> {
        if self.store.has(origin)? {
            return Ok(());
        }
        let data = ReachabilityData {
            parent: Hash::ZERO,
            children: Vec::new(),
            interval: Interval::new(1, INITIAL_INTERVAL_END),
            height: 0,
            future_covering_set: Vec::new(),
        };
        self.store.insert(origin, &data)?;
        self.store.set_reindex_root(origin)
    }

    /// Inserts `block` into the reachability structure under `selected_parent` and
    /// records `block` in the future covering set of non-chain `other_parents`.
    pub fn add_dag_block(
        &self,
        block: Hash,
        selected_parent: Hash,
        other_parents: &[Hash],
    ) -> Result<(), DbError> {
        if self.store.has(block)? {
            return Ok(());
        }
        self.add_tree_child(selected_parent, block)?;

        let inquirer = ReachabilityInquirer::new(self.store);
        for &parent in other_parents {
            if parent == selected_parent {
                continue;
            }
            if !inquirer.is_dag_ancestor_of(parent, selected_parent)? {
                let mut parent_data = self.store.get(parent)?.ok_or(DbError::KeyNotFound)?;
                if !parent_data.future_covering_set.contains(&block) {
                    parent_data.future_covering_set.push(block);
                    self.store.insert(parent, &parent_data)?;
                }
            }
        }
        Ok(())
    }

    /// Attaches `child` as a reachability tree child of `parent`, reindexing if interval slack is exhausted.
    pub fn add_tree_child(&self, parent: Hash, child: Hash) -> Result<(), DbError> {
        let parent_data = self.store.get(parent)?.ok_or(DbError::KeyNotFound)?;
        let used_end = match parent_data.children.last() {
            Some(&last_child) => {
                self.store
                    .get(last_child)?
                    .ok_or(DbError::KeyNotFound)?
                    .interval
                    .end
            }
            None => parent_data.interval.start.saturating_sub(1),
        };

        // Reserve `parent_data.interval.end` for `parent` itself; children occupy `[start .. end - 1]`.
        let max_child_end = parent_data.interval.end.saturating_sub(1);
        let available = max_child_end.saturating_sub(used_end);

        if available == 0 {
            let reindex_root = self.store.get_reindex_root()?.unwrap_or(parent);
            reindex_intervals(self.store, reindex_root)?;
            return self.add_tree_child_after_reindex(parent, child);
        }

        let alloc_size = if available > DEFAULT_CHILD_ALLOCATION {
            DEFAULT_CHILD_ALLOCATION
        } else {
            (available / 2).max(1)
        };
        let child_start = used_end + 1;
        let child_end = child_start + alloc_size - 1;
        self.insert_child_record(parent, child, Interval::new(child_start, child_end))
    }

    fn add_tree_child_after_reindex(&self, parent: Hash, child: Hash) -> Result<(), DbError> {
        let parent_data = self.store.get(parent)?.ok_or(DbError::KeyNotFound)?;
        let used_end = match parent_data.children.last() {
            Some(&last_child) => {
                self.store
                    .get(last_child)?
                    .ok_or(DbError::KeyNotFound)?
                    .interval
                    .end
            }
            None => parent_data.interval.start.saturating_sub(1),
        };
        let max_child_end = parent_data.interval.end.saturating_sub(1);
        let available = max_child_end.saturating_sub(used_end);
        if available == 0 {
            return Err(DbError::Backend(String::from(
                "reachability interval exhausted even after reindex",
            )));
        }
        let alloc_size = (available / 2).max(1);
        let child_start = used_end + 1;
        let child_end = child_start + alloc_size - 1;
        self.insert_child_record(parent, child, Interval::new(child_start, child_end))
    }

    fn insert_child_record(
        &self,
        parent: Hash,
        child: Hash,
        interval: Interval,
    ) -> Result<(), DbError> {
        let mut parent_data = self.store.get(parent)?.ok_or(DbError::KeyNotFound)?;
        let child_data = ReachabilityData {
            parent,
            children: Vec::new(),
            interval,
            height: parent_data.height + 1,
            future_covering_set: Vec::new(),
        };
        parent_data.children.push(child);
        self.store.insert(child, &child_data)?;
        self.store.insert(parent, &parent_data)
    }
}
