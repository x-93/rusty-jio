//! Pruning point advancement rules along the selected-parent chain.

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::ghostdag::DbGhostdagStore;
use crate::processes::block_depth::walk_selected_chain_back;

/// Computes the next pruning point given `virtual_selected_parent` and `pruning_depth`.
pub fn calc_next_pruning_point<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    virtual_selected_parent: Hash,
    pruning_depth: u64,
) -> Result<Hash, DbError> {
    walk_selected_chain_back(ghostdag, virtual_selected_parent, pruning_depth)
}
