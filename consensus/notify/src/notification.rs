//! Consensus notification payloads.

use jio_consensus_core::blockhash::BlockHash;

/// Events emitted by consensus state transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notification {
    /// A block was added to the DAG.
    BlockAdded {
        /// Hash of the newly added block.
        hash: BlockHash,
    },
}
