//! Pruning point advancement rules along the selected-parent chain.

use std::collections::HashSet;

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::ghostdag::{DbGhostdagStore, GhostdagStoreReader};
use crate::processes::block_depth::walk_selected_chain_back;

/// Computes the next pruning point given `virtual_selected_parent` and `pruning_depth`.
pub fn calc_next_pruning_point<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    virtual_selected_parent: Hash,
    pruning_depth: u64,
) -> Result<Hash, DbError> {
    walk_selected_chain_back(ghostdag, virtual_selected_parent, pruning_depth)
}

/// Returns `true` when `candidate_blue_score` is strictly ahead of `current_blue_score`
/// and at least `max(pruning_depth, finality_depth)` behind `tip_blue_score`.
pub const fn should_advance_pruning_point(
    current_blue_score: u64,
    candidate_blue_score: u64,
    tip_blue_score: u64,
    pruning_depth: u64,
    finality_depth: u64,
) -> bool {
    let required_depth = if pruning_depth >= finality_depth {
        pruning_depth
    } else {
        finality_depth
    };
    candidate_blue_score > current_blue_score
        && tip_blue_score >= candidate_blue_score.saturating_add(required_depth)
}

/// Finds a deterministic, strictly forward pruning-point candidate along `selected_tip`'s
/// selected-parent chain.
///
/// Fast-exits in $O(1)$ whenever `tip_blue_score <= current_blue_score + max(pruning_depth, finality_depth)`.
/// Guards against cycles and guarantees the returned candidate strictly advances `blue_score`.
pub fn find_pruning_candidate<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    selected_tip: Hash,
    current_pruning_point: Hash,
    pruning_depth: u64,
    finality_depth: u64,
) -> Result<Option<Hash>, DbError> {
    if selected_tip == Hash::ZERO {
        return Ok(None);
    }
    let required_depth = pruning_depth.max(finality_depth);
    let tip_blue_score = ghostdag.get_blue_score(selected_tip)?;
    let current_blue_score = if current_pruning_point == Hash::ZERO {
        0
    } else {
        ghostdag.get_blue_score(current_pruning_point)?
    };
    if tip_blue_score <= current_blue_score.saturating_add(required_depth) {
        return Ok(None);
    }

    let target_blue_score = tip_blue_score.saturating_sub(required_depth);
    let mut cursor = selected_tip;
    let mut seen = HashSet::new();

    while cursor != Hash::ZERO && seen.insert(cursor) {
        if cursor == current_pruning_point {
            return Ok(None);
        }
        let Some(gd) = ghostdag.get(cursor)? else {
            return Ok(None);
        };
        if should_advance_pruning_point(
            current_blue_score,
            gd.blue_score,
            tip_blue_score,
            pruning_depth,
            finality_depth,
        ) && gd.blue_score <= target_blue_score
        {
            return Ok(Some(cursor));
        }
        if gd.blue_score <= current_blue_score {
            return Ok(None);
        }
        cursor = gd.selected_parent;
    }

    Ok(None)
}
