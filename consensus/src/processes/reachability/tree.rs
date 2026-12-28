//! Reachability tree insertion, interval allocation, bounded reindexing,
//! and sorted/compacted future covering set maintenance.

use std::collections::{HashMap, HashSet, VecDeque};

use jio_consensus_core::config::constants::perf::{DEFAULT_REINDEX_DEPTH, DEFAULT_REINDEX_SLACK};
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::ReachabilityInquirer;
use crate::processes::reachability::interval::Interval;
use crate::processes::reachability::reindex::try_reindex_for_new_child;

/// Initial interval span allocated to the DAG origin/genesis root.
pub const INITIAL_INTERVAL_END: u64 = 1_u64 << 60;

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
    /// propagates `block` into the sorted, dominance-compacted `future_covering_set`
    /// of every non-chain merge-set ancestor of `block`.
    ///
    /// Callers that already hold the full GHOSTDAG mergeset should prefer
    /// [`Self::add_dag_block_with_mergeset`] to avoid discovering indirect
    /// non-tree merge ancestors from stored `future_covering_set` edges.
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
        let mut seed_parents: Vec<Hash> = Vec::new();
        let mut seen_seeds: HashSet<Hash> = HashSet::new();
        for &parent in other_parents {
            if parent == selected_parent || !seen_seeds.insert(parent) {
                continue;
            }
            if !inquirer.is_dag_ancestor_of(parent, selected_parent)? {
                seed_parents.push(parent);
            }
        }
        if seed_parents.is_empty() {
            return Ok(());
        }

        let mergeset = self.collect_non_chain_mergeset(block, selected_parent, &seed_parents)?;
        let block_interval = self
            .store
            .get_data(block)?
            .ok_or(DbError::KeyNotFound)?
            .interval;
        for anc in mergeset {
            self.insert_future_covering_set(anc, block, block_interval)?;
        }
        Ok(())
    }

    /// Inserts `block` under `selected_parent` and records `block` in the sorted,
    /// dominance-compacted `future_covering_set` of every non-chain block in `mergeset`
    /// in $O(|\text{mergeset}| \cdot \log |\text{fcs}|)$ time.
    pub fn add_dag_block_with_mergeset(
        &self,
        block: Hash,
        selected_parent: Hash,
        mergeset: &[Hash],
    ) -> Result<(), DbError> {
        if self.store.has(block)? {
            return Ok(());
        }
        self.add_tree_child(selected_parent, block)?;

        let block_interval = self
            .store
            .get_data(block)?
            .ok_or(DbError::KeyNotFound)?
            .interval;
        let inquirer = ReachabilityInquirer::new(self.store);
        let mut seen: HashSet<Hash> = HashSet::new();
        for &merged in mergeset {
            if merged == block || merged == selected_parent || !seen.insert(merged) {
                continue;
            }
            if !inquirer.is_dag_ancestor_of(merged, selected_parent)? {
                self.insert_future_covering_set(merged, block, block_interval)?;
            }
        }
        Ok(())
    }

    /// Attaches `child` as a reachability tree child of `parent`, performing bounded
    /// subtree reindexing and `reindex_root` advancement if interval slack is exhausted.
    pub fn add_tree_child(&self, parent: Hash, child: Hash) -> Result<(), DbError> {
        let parent_data = self.store.get_data(parent)?.ok_or(DbError::KeyNotFound)?;
        let is_first_child = parent_data.children.is_empty();
        let available = self.available_child_slack_from_data(&parent_data)?;

        let (used_end, alloc_size) = if available == 0 {
            self.reindex_for_child(parent)?;
            let refreshed = self.store.get_data(parent)?.ok_or(DbError::KeyNotFound)?;
            let avail_after = self.available_child_slack_from_data(&refreshed)?;
            if avail_after == 0 {
                return Err(DbError::Backend(format!(
                    "reachability interval exhausted even after bounded reindex (parent={parent}, interval={:?}, children={})",
                    refreshed.interval,
                    refreshed.children.len()
                )));
            }
            let used = self.used_child_end(&refreshed)?;
            let alloc = choose_child_allocation(avail_after, refreshed.children.is_empty());
            (used, alloc)
        } else {
            let used = self.used_child_end(&parent_data)?;
            let alloc = choose_child_allocation(available, is_first_child);
            (used, alloc)
        };

        let child_start = used_end.saturating_add(1);
        let child_end = child_start.saturating_add(alloc_size.saturating_sub(1));
        self.insert_child_record(parent, child, Interval::new(child_start, child_end))?;
        self.maybe_advance_reindex_root(child)
    }

    /// Collects every non-past ancestor of `seed_parents`, covering both selected-parent
    /// tree chains (`chain_anc -> other_parent -> merge`) and indirect non-tree merge edges
    /// (`b -> m1 -> m2`) present in stored `future_covering_set` entries.
    fn collect_non_chain_mergeset(
        &self,
        new_block: Hash,
        selected_parent: Hash,
        seed_parents: &[Hash],
    ) -> Result<Vec<Hash>, DbError> {
        let inquirer = ReachabilityInquirer::new(self.store);
        let sp_interval = self
            .store
            .get_data(selected_parent)?
            .ok_or(DbError::KeyNotFound)?
            .interval;
        let origin = self.find_origin(selected_parent)?;
        let reverse_fcs = self.build_reverse_fcs_index(origin, new_block, sp_interval)?;

        let mut visited: HashSet<Hash> = HashSet::new();
        let mut queue: VecDeque<Hash> = VecDeque::new();
        let mut result: Vec<Hash> = Vec::new();

        for &seed in seed_parents {
            if visited.insert(seed) {
                queue.push_back(seed);
            }
        }

        while let Some(node) = queue.pop_front() {
            if node == Hash::ZERO || node == selected_parent || node == new_block {
                continue;
            }
            if inquirer.is_dag_ancestor_of(node, selected_parent)? {
                continue;
            }
            result.push(node);

            if let Some(node_data) = self.store.get_data(node)? {
                let parent = node_data.parent;
                if parent != Hash::ZERO && visited.insert(parent) {
                    queue.push_back(parent);
                }
            }
            if let Some(owners) = reverse_fcs.get(&node) {
                for &owner in owners {
                    if visited.insert(owner) {
                        queue.push_back(owner);
                    }
                }
            }
        }

        Ok(result)
    }

    /// Walks up `parent` links from `start` to locate the DAG origin (`parent == Hash::ZERO`).
    fn find_origin(&self, start: Hash) -> Result<Hash, DbError> {
        let mut cur = start;
        let mut seen: HashSet<Hash> = HashSet::new();
        loop {
            if !seen.insert(cur) {
                return Err(DbError::Backend(String::from(
                    "cycle detected while walking reachability parent chain",
                )));
            }
            let data = self.store.get_data(cur)?.ok_or(DbError::KeyNotFound)?;
            if data.parent == Hash::ZERO {
                return Ok(cur);
            }
            cur = data.parent;
        }
    }

    /// Builds a transient `target -> [owner]` map over nodes with non-empty `future_covering_set`,
    /// skipping `new_block` and skipping `fcs` inspection for chain ancestors of `selected_parent`.
    fn build_reverse_fcs_index(
        &self,
        origin: Hash,
        new_block: Hash,
        sp_interval: Interval,
    ) -> Result<HashMap<Hash, Vec<Hash>>, DbError> {
        let mut reverse: HashMap<Hash, Vec<Hash>> = HashMap::new();
        let mut stack: Vec<Hash> = vec![origin];
        let mut seen: HashSet<Hash> = HashSet::new();

        while let Some(node) = stack.pop() {
            if node == new_block || !seen.insert(node) {
                continue;
            }
            let data = self.store.get_data(node)?.ok_or(DbError::KeyNotFound)?;
            if !data.future_covering_set.is_empty() && !data.interval.contains(sp_interval) {
                for &target in &data.future_covering_set {
                    reverse.entry(target).or_default().push(node);
                }
            }
            for &child in &data.children {
                if child != new_block {
                    stack.push(child);
                }
            }
        }
        Ok(reverse)
    }

    /// Inserts `new_hash` (with `new_interval`) into `node`'s `future_covering_set`,
    /// maintaining strict ascending order by `interval.start`, pairwise disjointness,
    /// and dominance compaction (removing any entries strictly contained in `new_interval`
    /// and skipping insertion if already covered by an existing entry).
    fn insert_future_covering_set(
        &self,
        node: Hash,
        new_hash: Hash,
        new_interval: Interval,
    ) -> Result<(), DbError> {
        if new_interval.is_empty() {
            return Ok(());
        }
        let mut data = self.store.get(node)?.ok_or(DbError::KeyNotFound)?;
        if data.interval.contains(new_interval) {
            return Ok(());
        }

        let fcs = &mut data.future_covering_set;
        let mut lo = 0_usize;
        let mut hi = fcs.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let Some(&fc_hash) = fcs.get(mid) else {
                return Err(DbError::Backend(String::from(
                    "binary search index out of bounds in future_covering_set",
                )));
            };
            let fc_interval = self
                .store
                .get_data(fc_hash)?
                .ok_or(DbError::KeyNotFound)?
                .interval;
            if fc_interval.start <= new_interval.start {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        let mut remove_start = lo;
        if lo > 0 {
            let Some(&prev_hash) = fcs.get(lo - 1) else {
                return Err(DbError::Backend(String::from(
                    "previous index out of bounds in future_covering_set",
                )));
            };
            let prev_interval = self
                .store
                .get_data(prev_hash)?
                .ok_or(DbError::KeyNotFound)?
                .interval;
            if prev_hash == new_hash || prev_interval.contains(new_interval) {
                return Ok(());
            }
            if new_interval.contains(prev_interval) {
                remove_start = lo - 1;
            } else if prev_interval.end >= new_interval.start {
                return Err(DbError::Backend(String::from(
                    "overlapping non-nested reachability intervals in future_covering_set",
                )));
            }
        }

        let mut remove_end = lo;
        while let Some(&next_hash) = fcs.get(remove_end) {
            let next_interval = self
                .store
                .get_data(next_hash)?
                .ok_or(DbError::KeyNotFound)?
                .interval;
            if next_interval.start > new_interval.end {
                break;
            }
            if next_hash == new_hash || new_interval.contains(next_interval) {
                remove_end = remove_end.saturating_add(1);
            } else if next_interval.contains(new_interval) {
                return Ok(());
            } else {
                return Err(DbError::Backend(String::from(
                    "overlapping non-nested reachability intervals in future_covering_set",
                )));
            }
        }

        if remove_start == remove_end {
            fcs.insert(remove_start, new_hash);
        } else {
            fcs.splice(remove_start..remove_end, std::iter::once(new_hash));
        }
        self.store.insert(node, &data)
    }

    /// Performs bounded subtree reindexing when `parent` has exhausted child slack:
    /// 1. If `parent` is deep inside `subtree(reindex_root)`, tries advancing a
    ///    local root at distance `DEFAULT_REINDEX_DEPTH` above `parent`.
    /// 2. Otherwise tries reindexing `subtree(parent)`.
    /// 3. Next tries `subtree(reindex_root)` (if `parent` lies inside it).
    /// 4. Finally walks upward one ancestor at a time, validating parent-child
    ///    integrity without silently mutating links, stopping at the lowest ancestor
    ///    that can fit a new child.
    fn reindex_for_child(&self, parent: Hash) -> Result<(), DbError> {
        let parent_data = self.store.get_data(parent)?.ok_or(DbError::KeyNotFound)?;
        let current_rr = self.store.get_reindex_root()?;

        // 1. Try bounded local subtree rooted DEFAULT_REINDEX_DEPTH above `parent`.
        if let Some(rr) = current_rr {
            let rr_data = self.store.get_data(rr)?.ok_or(DbError::KeyNotFound)?;
            if rr_data.interval.contains(parent_data.interval)
                && parent_data.height.saturating_sub(rr_data.height) >= DEFAULT_REINDEX_DEPTH
            {
                let candidate_rr = self.walk_up_steps(parent, rr, DEFAULT_REINDEX_DEPTH)?;
                if candidate_rr != rr
                    && try_reindex_for_new_child(self.store, candidate_rr, parent)?
                    && self.available_child_slack(parent)? > 0
                {
                    self.store.set_reindex_root(candidate_rr)?;
                    return Ok(());
                }
            }
        }

        // 2. Try reindexing `parent`'s own subtree (avoids touching any ancestor).
        if try_reindex_for_new_child(self.store, parent, parent)?
            && self.available_child_slack(parent)? > 0
        {
            return Ok(());
        }

        // 3. Try reindexing the current bounded `reindex_root` subtree.
        if let Some(rr) = current_rr {
            let rr_data = self.store.get_data(rr)?.ok_or(DbError::KeyNotFound)?;
            if rr != parent
                && rr_data.interval.contains(parent_data.interval)
                && try_reindex_for_new_child(self.store, rr, parent)?
                && self.available_child_slack(parent)? > 0
            {
                return Ok(());
            }
        }

        // 4. Escalate upward one ancestor at a time, validating parent-child integrity.
        let mut child = parent;
        let mut cur = parent_data.parent;
        let mut seen: HashSet<Hash> = HashSet::new();
        seen.insert(parent);

        while cur != Hash::ZERO {
            if !seen.insert(cur) {
                return Err(DbError::Backend(String::from(
                    "cycle detected during reachability reindex escalation",
                )));
            }
            let cur_data = self.store.get_data(cur)?.ok_or(DbError::KeyNotFound)?;
            if !cur_data.children.contains(&child) {
                return Err(DbError::Backend(format!(
                    "broken reachability parent-child link: {cur} does not list {child} as a child"
                )));
            }
            if try_reindex_for_new_child(self.store, cur, parent)?
                && self.available_child_slack(parent)? > 0
            {
                return Ok(());
            }
            child = cur;
            cur = cur_data.parent;
        }

        Err(DbError::Backend(format!(
            "reachability interval exhausted across ancestor chain of {parent}"
        )))
    }

    /// Advances `reindex_root` monotonically along the chain toward `tip` once
    /// `height(tip) - height(reindex_root) > DEFAULT_REINDEX_DEPTH`.
    fn maybe_advance_reindex_root(&self, tip: Hash) -> Result<(), DbError> {
        let Some(current_rr) = self.store.get_reindex_root()? else {
            return self.store.set_reindex_root(tip);
        };
        let rr_data = self
            .store
            .get_data(current_rr)?
            .ok_or(DbError::KeyNotFound)?;
        let tip_data = self.store.get_data(tip)?.ok_or(DbError::KeyNotFound)?;

        if !rr_data.interval.contains(tip_data.interval) {
            return Ok(());
        }
        if tip_data.height.saturating_sub(rr_data.height) <= DEFAULT_REINDEX_DEPTH {
            return Ok(());
        }

        let new_rr = self.walk_up_steps(tip, current_rr, DEFAULT_REINDEX_DEPTH)?;
        if new_rr == current_rr {
            return Ok(());
        }
        let new_rr_data = self.store.get_data(new_rr)?.ok_or(DbError::KeyNotFound)?;
        let dist = tip_data.height.saturating_sub(new_rr_data.height);
        if new_rr_data.height > rr_data.height && new_rr_data.interval.size() > dist {
            self.store.set_reindex_root(new_rr)?;
        }
        Ok(())
    }

    /// Walks up at most `steps` parent links from `start`, stopping early if `stop_at`
    /// or `Hash::ZERO` is reached.
    fn walk_up_steps(&self, start: Hash, stop_at: Hash, steps: u64) -> Result<Hash, DbError> {
        let mut cur = start;
        let mut remaining = steps;
        let mut seen: HashSet<Hash> = HashSet::new();
        while remaining > 0 && cur != stop_at {
            if !seen.insert(cur) {
                return Err(DbError::Backend(String::from(
                    "cycle detected while advancing reachability reindex_root",
                )));
            }
            let data = self.store.get_data(cur)?.ok_or(DbError::KeyNotFound)?;
            if data.parent == Hash::ZERO {
                break;
            }
            cur = data.parent;
            remaining -= 1;
        }
        Ok(cur)
    }

    fn used_child_end(&self, parent_data: &ReachabilityData) -> Result<u64, DbError> {
        match parent_data.children.last() {
            Some(&last_child) => Ok(self
                .store
                .get_data(last_child)?
                .ok_or(DbError::KeyNotFound)?
                .interval
                .end),
            None => Ok(parent_data.interval.start.saturating_sub(1)),
        }
    }

    fn available_child_slack_from_data(
        &self,
        parent_data: &ReachabilityData,
    ) -> Result<u64, DbError> {
        let used_end = self.used_child_end(parent_data)?;
        let max_child_end = parent_data.interval.end.saturating_sub(1);
        Ok(max_child_end.saturating_sub(used_end))
    }

    fn available_child_slack(&self, parent: Hash) -> Result<u64, DbError> {
        let parent_data = self.store.get_data(parent)?.ok_or(DbError::KeyNotFound)?;
        self.available_child_slack_from_data(&parent_data)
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
            height: parent_data.height.saturating_add(1),
            future_covering_set: Vec::new(),
        };
        parent_data.children.push(child);
        self.store.insert(child, &child_data)?;
        self.store.insert(parent, &parent_data)
    }
}

/// Computes the child interval allocation size from `available` slack using
/// [`DEFAULT_REINDEX_SLACK`].
///
/// The first (selected-chain) child receives `available - DEFAULT_REINDEX_SLACK`
/// when `available > 2 * DEFAULT_REINDEX_SLACK`, leaving slack for future parallel
/// siblings on the parent. Subsequent sibling children receive at most
/// `DEFAULT_REINDEX_SLACK` (or half of `available` when tighter).
const fn choose_child_allocation(available: u64, is_first_child: bool) -> u64 {
    let double_slack = DEFAULT_REINDEX_SLACK.saturating_mul(2);
    if available > double_slack {
        if is_first_child {
            available.saturating_sub(DEFAULT_REINDEX_SLACK)
        } else {
            DEFAULT_REINDEX_SLACK
        }
    } else {
        let half = available / 2;
        if half == 0 { 1 } else { half }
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
    fn fcs_insert_compacts_equal_start_and_multiple_dominated_entries() {
        let db = Arc::new(MemoryStore::new());
        let store = DbReachabilityStore::new(db, CachePolicy::default());
        let tree = ReachabilityTree::new(&store);

        let g = Hash::from_u64_word(1);
        let a = Hash::from_u64_word(2);
        let b = Hash::from_u64_word(3);
        let c = Hash::from_u64_word(4);
        let d = Hash::from_u64_word(5);
        let e = Hash::from_u64_word(6);

        tree.init_origin(g).unwrap();
        tree.add_dag_block(a, g, &[]).unwrap();
        tree.add_dag_block(b, g, &[]).unwrap();
        tree.add_dag_block(c, a, &[]).unwrap();
        tree.add_dag_block(d, c, &[]).unwrap();
        tree.add_dag_block(e, a, &[]).unwrap();

        let a_iv = store.get_data(a).unwrap().unwrap().interval;
        let d_iv = store.get_data(d).unwrap().unwrap().interval;
        let e_iv = store.get_data(e).unwrap().unwrap().interval;
        assert_eq!(a_iv.start, d_iv.start);

        // Insert out-of-order: e first, then d (sorts before e).
        tree.insert_future_covering_set(b, e, e_iv).unwrap();
        tree.insert_future_covering_set(b, d, d_iv).unwrap();
        assert_eq!(
            store.get_data(b).unwrap().unwrap().future_covering_set,
            vec![d, e]
        );

        // Inserting `a` (same start as `d`, dominates both `d` and `e`) compacts to `[a]`.
        tree.insert_future_covering_set(b, a, a_iv).unwrap();
        assert_eq!(
            store.get_data(b).unwrap().unwrap().future_covering_set,
            vec![a]
        );

        // Re-inserting dominated `d` and `e` is a no-op.
        tree.insert_future_covering_set(b, d, d_iv).unwrap();
        tree.insert_future_covering_set(b, e, e_iv).unwrap();
        assert_eq!(
            store.get_data(b).unwrap().unwrap().future_covering_set,
            vec![a]
        );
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
