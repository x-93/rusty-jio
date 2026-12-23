//! Reachability tree insertion, interval allocation, and future covering set maintenance.

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::ReachabilityInquirer;
use crate::processes::reachability::interval::Interval;
use crate::processes::reachability::reindex::reindex_intervals_for;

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
            let mut reindex_root = self.store.get_reindex_root()?.unwrap_or(parent);
            reindex_intervals_for(self.store, reindex_root, Some(parent))?;
            if self.available_child_slack(parent)? == 0 {
                // Repair any broken parent->child link along `parent`'s ancestor chain
                // (e.g. from an earlier unserialized write) and walk to the DAG origin.
                let mut cur = parent;
                while let Some(cur_data) = self.store.get(cur)? {
                    let anc = cur_data.parent;
                    if anc == Hash::ZERO {
                        reindex_root = cur;
                        break;
                    }
                    if let Some(mut anc_data) = self.store.get(anc)?
                        && !anc_data.children.contains(&cur)
                    {
                        anc_data.children.push(cur);
                        self.store.insert(anc, &anc_data)?;
                    }
                    cur = anc;
                }
                reindex_intervals_for(self.store, reindex_root, Some(parent))?;
            }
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

    fn available_child_slack(&self, parent: Hash) -> Result<u64, DbError> {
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
        Ok(max_child_end.saturating_sub(used_end))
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
            return Err(DbError::Backend(format!(
                "reachability interval exhausted even after reindex (parent={parent}, interval={:?}, children={}, used_end={used_end}, max_child_end={max_child_end})",
                parent_data.interval,
                parent_data.children.len()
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

#[cfg(test)]
mod tests {
    use super::*;
    use jio_database::cache::CachePolicy;
    use jio_database::db::MemoryStore;
    use std::sync::Arc;

    #[test]
    fn reindex_preserves_tail_slack_for_parallel_children() {
        let db = Arc::new(MemoryStore::new());
        let store = DbReachabilityStore::new(db, CachePolicy::default());
        let tree = ReachabilityTree::new(&store);

        let origin = Hash::from_u64_word(1);
        tree.init_origin(origin).unwrap();

        // Give `parent` a small interval `[1, 100]` and let `c1` consume `[1, 99]`,
        // exhausting tail slack before adding a parallel sibling `c2`.
        let parent = Hash::from_u64_word(2);
        let c1 = Hash::from_u64_word(3);
        let c2 = Hash::from_u64_word(4);

        store
            .insert(
                parent,
                &ReachabilityData {
                    parent: origin,
                    children: vec![c1],
                    interval: Interval::new(1, 100),
                    height: 1,
                    future_covering_set: Vec::new(),
                },
            )
            .unwrap();
        store
            .insert(
                c1,
                &ReachabilityData {
                    parent,
                    children: Vec::new(),
                    interval: Interval::new(1, 99),
                    height: 2,
                    future_covering_set: Vec::new(),
                },
            )
            .unwrap();
        store.set_reindex_root(parent).unwrap();

        tree.add_tree_child(parent, c2).unwrap();
        let inq = ReachabilityInquirer::new(&store);
        assert!(inq.is_dag_ancestor_of(parent, c1).unwrap());
        assert!(inq.is_dag_ancestor_of(parent, c2).unwrap());
        assert!(!inq.is_dag_ancestor_of(c1, c2).unwrap());
    }

    #[test]
    fn parallel_branching_dag_never_exhausts_reachability_over_2000_blocks() {
        let db = Arc::new(MemoryStore::new());
        let store = DbReachabilityStore::new(db, CachePolicy::default());
        let tree = ReachabilityTree::new(&store);

        let genesis = Hash::from_u64_word(1);
        tree.init_origin(genesis).unwrap();

        let mut tip_a = genesis;
        let mut tip_b = genesis;
        for i in 2_u64..=2_000 {
            let h = Hash::from_u64_word(i);
            let selected = if i % 2 == 0 { tip_a } else { tip_b };
            let other = if i % 2 == 0 { tip_b } else { tip_a };
            tree.add_dag_block(h, selected, &[selected, other]).unwrap();
            if i % 3 == 0 {
                tip_a = h;
            } else {
                tip_b = h;
            }
        }
    }
}
