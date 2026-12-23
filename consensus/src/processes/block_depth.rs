//! Merge-depth root and finality point calculation along the selected-parent chain.

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::ghostdag::DbGhostdagStore;

/// Walks back up to `depth` steps along `selected_parent` links (iterative).
pub fn walk_selected_chain_back<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    start: Hash,
    depth: u64,
) -> Result<Hash, DbError> {
    let mut current = start;
    for _ in 0..depth {
        let Some(data) = ghostdag.get(current)? else {
            break;
        };
        if data.selected_parent == Hash::ZERO {
            break;
        }
        current = data.selected_parent;
    }
    Ok(current)
}

/// Computes `(merge_depth_root, finality_point)` for `selected_parent`.
pub fn calc_depth_points<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    selected_parent: Hash,
    merge_depth: u64,
    finality_depth: u64,
) -> Result<(Hash, Hash), DbError> {
    let merge_depth_root = walk_selected_chain_back(ghostdag, selected_parent, merge_depth)?;
    let finality_point = walk_selected_chain_back(ghostdag, selected_parent, finality_depth)?;
    Ok((merge_depth_root, finality_point))
}
