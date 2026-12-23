//! Consensus notification payloads.

use jio_consensus_core::blockhash::BlockHash;
use jio_consensus_core::tx::TransactionId;

/// Events emitted by consensus state transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notification {
    /// A block was added to the DAG.
    BlockAdded {
        /// Hash of the newly added block.
        hash: BlockHash,
    },
    /// The virtual selected-parent chain advanced or reorged.
    VirtualChainChanged {
        added_chain_block_hashes: Vec<BlockHash>,
        removed_chain_block_hashes: Vec<BlockHash>,
        accepted_transaction_ids: Vec<TransactionId>,
    },
    /// The UTXO set was overridden at a pruning point during IBD.
    PruningPointUtxoSetOverride { pruning_point: BlockHash },
    /// A new mining block template should be constructed.
    NewBlockTemplate,
    /// Virtual DAA score updated.
    VirtualDaaScoreChanged { virtual_daa_score: u64 },
    /// Sink blue score updated.
    SinkBlueScoreChanged { sink_blue_score: u64 },
    /// UTXO set entries changed for watched scripts/addresses.
    UtxosChanged { added: usize, removed: usize },
}
