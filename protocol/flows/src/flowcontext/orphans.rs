use std::collections::{HashMap, VecDeque};

use jio_consensus_core::block::Block;
use jio_hashes::Hash;

/// Bounded orphan block pool holding blocks awaiting missing parents.
#[derive(Debug)]
pub struct OrphanBlockPool {
    max_orphans: usize,
    blocks: HashMap<Hash, Block>,
    by_parent: HashMap<Hash, Vec<Hash>>,
    order: VecDeque<Hash>,
}

impl OrphanBlockPool {
    pub fn new(max_orphans: usize) -> Self {
        Self {
            max_orphans: max_orphans.max(16),
            blocks: HashMap::new(),
            by_parent: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn insert(&mut self, block: Block) {
        let hash = block.hash();
        if self.blocks.contains_key(&hash) {
            return;
        }
        if self.blocks.len() >= self.max_orphans
            && let Some(evicted) = self.order.pop_front()
            && let Some(evicted_block) = self.blocks.remove(&evicted)
        {
            for &parent in evicted_block.header.direct_parents() {
                if let Some(children) = self.by_parent.get_mut(&parent) {
                    children.retain(|h| *h != evicted);
                    if children.is_empty() {
                        self.by_parent.remove(&parent);
                    }
                }
            }
        }
        for &parent in block.header.direct_parents() {
            self.by_parent.entry(parent).or_default().push(hash);
        }
        self.blocks.insert(hash, block);
        self.order.push_back(hash);
    }

    /// Removes and returns all orphan blocks directly referencing `accepted_parent`.
    pub fn take_children(&mut self, accepted_parent: &Hash) -> Vec<Block> {
        let Some(child_hashes) = self.by_parent.remove(accepted_parent) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for ch in child_hashes {
            if let Some(blk) = self.blocks.remove(&ch) {
                out.push(blk);
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}
