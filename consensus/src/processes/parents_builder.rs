//! Multi-level superblock parent list construction.

use std::sync::Arc;

use jio_consensus_core::header::Header;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, calc_block_level};

/// Builds `parents_by_level` for a new block referencing `direct_parents` and `selected_parent_header`.
pub fn build_parents_by_level(
    direct_parents: Vec<Hash>,
    selected_parent_header: Option<&Header>,
    scratchpad: Option<Arc<EpochScratchpad>>,
    max_levels: usize,
) -> Vec<Vec<Hash>> {
    let mut levels = Vec::with_capacity(max_levels.max(1));
    if direct_parents.is_empty() {
        return levels;
    }
    levels.push(direct_parents.clone());

    let (Some(sp_header), Some(pad)) = (selected_parent_header, scratchpad) else {
        return levels;
    };
    let sp_level = calc_block_level(sp_header, pad, max_levels as u8).unwrap_or(0) as usize;
    for level in 1..max_levels {
        let mut level_parents = Vec::new();
        if level <= sp_level {
            level_parents.push(sp_header.hash);
        } else if let Some(inherited) = sp_header.parents_by_level.get(level) {
            level_parents.extend_from_slice(inherited);
        }
        if level_parents.is_empty() {
            break;
        }
        levels.push(level_parents);
    }
    levels
}
