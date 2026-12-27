use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;

use jio_consensus_core::block::Block;
use jio_hashes::Hash;

/// Default total memory cap for the orphan block pool (64 MiB).
pub const DEFAULT_MAX_ORPHAN_BYTES: usize = 64 * 1024 * 1024;
/// Default maximum number of orphan blocks allowed per individual peer.
pub const DEFAULT_MAX_ORPHANS_PER_PEER: usize = 64;

#[derive(Debug)]
struct OrphanEntry {
    block: Block,
    size_bytes: usize,
    peer: Option<SocketAddr>,
}

/// Estimates a block's in-memory wire footprint using saturating arithmetic.
pub fn estimate_block_bytes(block: &Block) -> usize {
    let mut size = 256usize;
    for level in &block.header.parents_by_level {
        size = size.saturating_add(level.len().saturating_mul(32));
    }
    for tx in &block.transactions {
        size = size.saturating_add(64);
        size = size.saturating_add(tx.payload.len());
        for input in &tx.inputs {
            size = size
                .saturating_add(48)
                .saturating_add(input.signature_script.len());
        }
        for output in &tx.outputs {
            size = size
                .saturating_add(16)
                .saturating_add(output.script_public_key.script().len());
        }
    }
    size
}

/// Bounded orphan block pool holding blocks awaiting missing parents, enforcing
/// entry count, total byte size, and per-peer quotas.
#[derive(Debug)]
pub struct OrphanBlockPool {
    max_orphans: usize,
    max_bytes: usize,
    max_per_peer: usize,
    total_bytes: usize,
    blocks: HashMap<Hash, OrphanEntry>,
    by_parent: HashMap<Hash, Vec<Hash>>,
    per_peer_counts: HashMap<SocketAddr, usize>,
    order: VecDeque<Hash>,
}

impl OrphanBlockPool {
    pub fn new(max_orphans: usize) -> Self {
        Self::with_limits(
            max_orphans,
            DEFAULT_MAX_ORPHAN_BYTES,
            DEFAULT_MAX_ORPHANS_PER_PEER,
        )
    }

    pub fn with_limits(max_orphans: usize, max_bytes: usize, max_per_peer: usize) -> Self {
        Self {
            max_orphans: max_orphans.max(16),
            max_bytes: max_bytes.max(1),
            max_per_peer: max_per_peer.max(1),
            total_bytes: 0,
            blocks: HashMap::new(),
            by_parent: HashMap::new(),
            per_peer_counts: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn insert(&mut self, block: Block) {
        let _ = self.insert_inner(None, block);
    }

    /// Inserts an orphan block attributed to `peer`, enforcing count, byte, and per-peer caps.
    /// Returns `true` if inserted, or `false` if duplicate or larger than `max_bytes`.
    pub fn insert_from_peer(&mut self, peer: SocketAddr, block: Block) -> bool {
        self.insert_inner(Some(peer), block)
    }

    fn insert_inner(&mut self, peer: Option<SocketAddr>, block: Block) -> bool {
        let hash = block.hash();
        if self.blocks.contains_key(&hash) {
            return false;
        }
        let size_bytes = estimate_block_bytes(&block);
        if size_bytes > self.max_bytes {
            return false;
        }

        // Enforce per-peer quota by evicting the oldest orphan from this same peer.
        if let Some(peer_addr) = peer {
            while self.per_peer_counts.get(&peer_addr).copied().unwrap_or(0) >= self.max_per_peer {
                let oldest_for_peer = self
                    .order
                    .iter()
                    .find(|h| {
                        self.blocks
                            .get(*h)
                            .and_then(|e| e.peer)
                            == Some(peer_addr)
                    })
                    .copied();
                if let Some(evicted) = oldest_for_peer {
                    let _ = self.remove_entry(&evicted);
                } else {
                    break;
                }
            }
        }

        // Enforce global count and byte caps (FIFO oldest-first eviction).
        while self.blocks.len() >= self.max_orphans
            || self.total_bytes.saturating_add(size_bytes) > self.max_bytes
        {
            let Some(evicted) = self.order.front().copied() else {
                break;
            };
            let _ = self.remove_entry(&evicted);
        }

        for &parent in block.header.direct_parents() {
            let children = self.by_parent.entry(parent).or_default();
            if !children.contains(&hash) {
                children.push(hash);
            }
        }
        if let Some(peer_addr) = peer {
            *self.per_peer_counts.entry(peer_addr).or_insert(0) += 1;
        }
        self.total_bytes = self.total_bytes.saturating_add(size_bytes);
        self.blocks.insert(
            hash,
            OrphanEntry {
                block,
                size_bytes,
                peer,
            },
        );
        self.order.push_back(hash);
        true
    }

    fn remove_entry(&mut self, hash: &Hash) -> Option<Block> {
        let entry = self.blocks.remove(hash)?;
        for &parent in entry.block.header.direct_parents() {
            if let Some(children) = self.by_parent.get_mut(&parent) {
                children.retain(|h| h != hash);
                if children.is_empty() {
                    self.by_parent.remove(&parent);
                }
            }
        }
        self.order.retain(|h| h != hash);
        self.total_bytes = self.total_bytes.saturating_sub(entry.size_bytes);
        if let Some(peer_addr) = entry.peer {
            if let Some(count) = self.per_peer_counts.get_mut(&peer_addr) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.per_peer_counts.remove(&peer_addr);
                }
            }
        }
        Some(entry.block)
    }

    /// Removes and returns all orphan blocks directly referencing `accepted_parent`,
    /// cleaning up stale references in all other parents' `by_parent` entries,
    /// `order`, `total_bytes`, and `per_peer_counts`.
    pub fn take_children(&mut self, accepted_parent: &Hash) -> Vec<Block> {
        let Some(child_hashes) = self.by_parent.remove(accepted_parent) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(child_hashes.len());
        for ch in child_hashes {
            if let Some(blk) = self.remove_entry(&ch) {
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

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn peer_count(&self, peer: &SocketAddr) -> usize {
        self.per_peer_counts.get(peer).copied().unwrap_or(0)
    }

    pub fn by_parent_len(&self) -> usize {
        self.by_parent.len()
    }
}
