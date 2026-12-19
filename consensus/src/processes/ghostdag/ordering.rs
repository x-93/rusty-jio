//! Deterministic GHOSTDAG / DAGKNIGHT block ordering by accumulated blue work and hash tie-break.

use std::cmp::Ordering;

use jio_consensus_core::BlueWorkType;
use jio_hashes::Hash;

/// Block reference ordered by `blue_work` (ascending) with deterministic `Hash` tie-breaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortableBlock {
    /// Block hash.
    pub hash: Hash,
    /// Accumulated blue work of the block.
    pub blue_work: BlueWorkType,
}

impl SortableBlock {
    /// Creates a [`SortableBlock`].
    pub const fn new(hash: Hash, blue_work: BlueWorkType) -> Self {
        Self { hash, blue_work }
    }
}

impl Ord for SortableBlock {
    fn cmp(&self, other: &Self) -> Ordering {
        match self.blue_work.cmp(&other.blue_work) {
            Ordering::Equal => self.hash.cmp(&other.hash),
            ord => ord,
        }
    }
}

impl PartialOrd for SortableBlock {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
