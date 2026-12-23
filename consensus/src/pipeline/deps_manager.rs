//! Pipeline dependency & orphan-block tracking manager.

use std::collections::HashMap;
use std::sync::Mutex;

use jio_consensus_core::block::Block;
use jio_hashes::Hash;

/// Tracks orphan blocks waiting on missing parent hashes.
#[derive(Debug, Default)]
pub struct DepsManager {
    waiting_on: Mutex<HashMap<Hash, Vec<Block>>>,
}

impl DepsManager {
    /// Creates an empty [`DepsManager`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `block` as waiting on `missing_parent`.
    pub fn register_orphan(&self, missing_parent: Hash, block: Block) {
        if let Ok(mut guard) = self.waiting_on.lock() {
            guard.entry(missing_parent).or_default().push(block);
        }
    }

    /// Removes and returns any orphan blocks that were waiting on `parent_hash`.
    pub fn take_ready_children(&self, parent_hash: Hash) -> Vec<Block> {
        self.waiting_on
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(&parent_hash))
            .unwrap_or_default()
    }

    /// Returns the number of distinct missing parent hashes currently blocking orphans.
    pub fn pending_parents(&self) -> usize {
        self.waiting_on.lock().map(|g| g.len()).unwrap_or(0)
    }
}
