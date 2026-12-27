//! Pruning processor pipeline stage.

use std::collections::HashSet;

use jio_consensus_core::config::params::Params;
use jio_database::db::KeyValueStore;
use jio_hashes::Hash;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::stores::pruning::PruningPointInfo;
use crate::processes::pruning::find_pruning_candidate;
use crate::processes::reachability::inquirer::ReachabilityInquirer;

/// Evaluates and persists monotonic pruning-point advancement along the selected-parent chain.
pub struct PruningProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
}

impl<'a, S: KeyValueStore> PruningProcessor<'a, S> {
    pub const fn new(storage: &'a ConsensusStorage<S>, params: &'a Params) -> Self {
        Self { storage, params }
    }

    /// Returns `Some(pruning_candidate)` if `virtual_daa_score` exceeds `pruning_depth`.
    ///
    /// Uses compact header reads and cycle guarding to avoid deserializing `parents_by_level`.
    pub fn check_pruning_ready(
        &self,
        selected_tip: Hash,
        virtual_daa_score: u64,
    ) -> Result<Option<Hash>, ConsensusError> {
        if virtual_daa_score <= self.params.pruning_depth {
            return Ok(None);
        }
        let target_daa = virtual_daa_score.saturating_sub(self.params.pruning_depth);
        let mut cursor = Some(selected_tip);
        let mut seen = HashSet::new();
        while let Some(hash) = cursor {
            if hash == Hash::ZERO || !seen.insert(hash) {
                break;
            }
            let Some(compact) = self.storage.headers.get_compact(hash)? else {
                break;
            };
            if compact.daa_score <= target_daa {
                return Ok(Some(hash));
            }
            cursor = self
                .storage
                .ghostdag
                .get(hash)?
                .map(|gd| gd.selected_parent)
                .filter(|&sp| sp != Hash::ZERO);
        }
        Ok(None)
    }

    /// Advances the persisted pruning point monotonically if `selected_tip` is sufficiently
    /// deep beyond the current pruning point and finality depth.
    ///
    /// Verifies that the candidate is strictly in the future of the current pruning point
    /// (so it can never regress or hop to a competing fork) and records the transition in
    /// both `past_pruning_points` and `pruning`.
    ///
    /// Cache-safety note: `DbPastPruningPointsStore` wraps `CachedDbAccess` (which holds a
    /// private cache with no staged-batch API in `jio-database`), so bypassing it with a raw
    /// `WriteBatch` would risk cache desync. Writing `past_pruning_points.insert` strictly
    /// **before** `pruning.set` keeps restarts crash-safe and idempotent: if interrupted
    /// between the two writes, `pruning.index` stays at the prior value and the next
    /// advancement deterministically overwrites `past_pruning_points[next.index]`.
    pub fn try_advance_pruning_point(
        &self,
        selected_tip: Hash,
    ) -> Result<Option<PruningPointInfo>, ConsensusError> {
        let current = self
            .storage
            .pruning
            .get()?
            .unwrap_or(PruningPointInfo {
                pruning_point: self.params.genesis.hash,
                index: 0,
            });

        let Some(candidate) = find_pruning_candidate(
            &self.storage.ghostdag,
            selected_tip,
            current.pruning_point,
            self.params.pruning_depth,
            self.params.finality_depth,
        )?
        else {
            return Ok(None);
        };

        // Ensure strict forward ancestry: candidate must descend from the current pruning point.
        if current.pruning_point != Hash::ZERO
            && !ReachabilityInquirer::new(&self.storage.reachability)
                .is_dag_ancestor_of(current.pruning_point, candidate)?
        {
            return Ok(None);
        }

        let next = PruningPointInfo {
            pruning_point: candidate,
            index: current.index.saturating_add(1),
        };
        self.storage
            .past_pruning_points
            .insert(next.index, next.pruning_point)?;
        self.storage.pruning.set(next)?;
        Ok(Some(next))
    }

    /// Safely deletes up to `max_to_prune` finalized `block_txs` bodies strictly in the
    /// `selected_parent` past of `pruning_point`.
    ///
    /// Uses a cycle guard (`HashSet`) and skips `pruning_point` itself, `genesis`, and any
    /// active tip. Never deletes `headers`, `ghostdag`, `reachability`, or `utxo_set` entries.
    /// Deletions go through `DbBlockTransactionsStore::delete` so both disk and cache stay
    /// coherent.
    pub fn prune_finalized_block_bodies(
        &self,
        pruning_point: Hash,
        max_to_prune: usize,
    ) -> Result<usize, ConsensusError> {
        if max_to_prune == 0
            || pruning_point == Hash::ZERO
            || pruning_point == self.params.genesis.hash
        {
            return Ok(0);
        }

        let active_tips: HashSet<Hash> = self.storage.tips.get()?.into_iter().collect();
        let mut seen = HashSet::new();
        seen.insert(pruning_point);

        let mut cursor = self
            .storage
            .ghostdag
            .get(pruning_point)?
            .map(|gd| gd.selected_parent)
            .filter(|&sp| sp != Hash::ZERO);

        let mut pruned = 0_usize;
        while pruned < max_to_prune
            && let Some(hash) = cursor
        {
            if hash == self.params.genesis.hash || !seen.insert(hash) {
                break;
            }
            let next_cursor = self
                .storage
                .ghostdag
                .get(hash)?
                .map(|gd| gd.selected_parent)
                .filter(|&sp| sp != Hash::ZERO);

            if !active_tips.contains(&hash) && self.storage.block_txs.has(hash)? {
                self.storage.block_txs.delete(hash)?;
                pruned = pruned.saturating_add(1);
            }
            cursor = next_cursor;
        }
        Ok(pruned)
    }
}
