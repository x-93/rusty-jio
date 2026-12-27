//! Reachability ancestor/descendant query interface.

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::DbReachabilityStore;
use crate::processes::reachability::interval::Interval;

/// Checks if `ancestor` contains `descendant` by interval containment.
pub const fn is_dag_ancestor(ancestor: Interval, descendant: Interval) -> bool {
    ancestor.contains(descendant)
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
        let Some(anc_data) = self.store.get_data(ancestor)? else {
            return Ok(false);
        };
        let Some(desc_data) = self.store.get_data(descendant)? else {
            return Ok(false);
        };
        Ok(anc_data.interval.contains(desc_data.interval))
    }

    /// Returns `true` if `ancestor` is a full BlockDAG ancestor of `descendant`
    /// in $O(\log |\text{fcs}|)$ via chain-interval containment and binary search
    /// over `ancestor`'s sorted, dominance-compacted `future_covering_set`.
    pub fn is_dag_ancestor_of(&self, ancestor: Hash, descendant: Hash) -> Result<bool, DbError> {
        if ancestor == descendant {
            return self.store.has(ancestor);
        }

        let Some(anc_data) = self.store.get_data(ancestor)? else {
            return Ok(false);
        };
        let Some(desc_data) = self.store.get_data(descendant)? else {
            return Ok(false);
        };
        let desc_interval = desc_data.interval;
        if desc_interval.is_empty() {
            return Ok(false);
        }
        if anc_data.interval.contains(desc_interval) {
            return Ok(true);
        }

        self.future_covering_set_contains(&anc_data.future_covering_set, desc_interval)
    }

    /// Returns `true` if any interval in the sorted, disjoint `fcs` contains `target`.
    ///
    /// Runs in $O(\log |\text{fcs}|)$ time using binary search on `interval.start`.
    pub(crate) fn future_covering_set_contains(
        &self,
        fcs: &[Hash],
        target: Interval,
    ) -> Result<bool, DbError> {
        if fcs.is_empty() || target.is_empty() {
            return Ok(false);
        }

        let target_start = target.start;
        let mut lo = 0_usize;
        let mut hi = fcs.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let Some(&fc_hash) = fcs.get(mid) else {
                return Ok(false);
            };
            let fc_data = self.store.get_data(fc_hash)?.ok_or(DbError::KeyNotFound)?;
            if fc_data.interval.start <= target_start {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        if lo == 0 {
            return Ok(false);
        }
        let Some(&candidate) = fcs.get(lo - 1) else {
            return Ok(false);
        };
        let cand_data = self
            .store
            .get_data(candidate)?
            .ok_or(DbError::KeyNotFound)?;
        Ok(cand_data.interval.contains(target))
    }
}
