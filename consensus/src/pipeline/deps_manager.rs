//! Pipeline dependency & orphan-block tracking manager.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use jio_consensus_core::block::Block;
use jio_hashes::Hash;

/// Maximum number of orphan blocks retained in memory to prevent DoS.
const MAX_ORPHAN_BLOCKS: usize = 1_024;
/// Maximum number of orphan blocks waiting on any single parent hash.
const MAX_ORPHANS_PER_PARENT: usize = 64;

/// Tracks orphan blocks waiting on missing parent hashes with bounded capacity.
#[derive(Debug, Default)]
pub struct DepsManager {
    waiting_on: Mutex<HashMap<Hash, Vec<Block>>>,
    fifo: Mutex<VecDeque<(Hash, Hash)>>,
}

impl DepsManager {
    /// Creates an empty [`DepsManager`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `block` as waiting on `missing_parent`, evicting oldest orphans if full.
    pub fn register_orphan(&self, missing_parent: Hash, block: Block) {
        let Ok(mut guard) = self.waiting_on.lock() else {
            return;
        };
        let Ok(mut fifo) = self.fifo.lock() else {
            return;
        };

        let block_hash = block.header.hash;
        if let Some(existing) = guard.get(&missing_parent) {
            if existing.iter().any(|b| b.header.hash == block_hash)
                || existing.len() >= MAX_ORPHANS_PER_PARENT
            {
                return;
            }
        }
        while fifo.len() >= MAX_ORPHAN_BLOCKS {
            if let Some((old_parent, old_hash)) = fifo.pop_front()
                && let Some(list) = guard.get_mut(&old_parent)
            {
                list.retain(|b| b.header.hash != old_hash);
                if list.is_empty() {
                    guard.remove(&old_parent);
                }
            }
        }
        guard.entry(missing_parent).or_default().push(block);
        fifo.push_back((missing_parent, block_hash));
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
