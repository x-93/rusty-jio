use std::sync::Arc;
use jio_consensus_core::block::Block;
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockAddedNotification {
    pub block: Block,
}

impl BlockAddedNotification {
    pub fn new(block: Block) -> Self {
        Self { block }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SinkBlueScoreChangedNotification {
    pub sink_blue_score: u64,
}

impl SinkBlueScoreChangedNotification {
    pub fn new(sink_blue_score: u64) -> Self {
        Self { sink_blue_score }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UtxosChangedNotification {
    pub accumulated_diff: Arc<UtxoDiff>,
    pub virtual_parents: Arc<Vec<Hash>>,
}

impl UtxosChangedNotification {
    pub fn new(accumulated_diff: Arc<UtxoDiff>, virtual_parents: Arc<Vec<Hash>>) -> Self {
        Self { accumulated_diff, virtual_parents }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VirtualDaaScoreChangedNotification {
    pub virtual_daa_score: u64,
}

impl VirtualDaaScoreChangedNotification {
    pub fn new(virtual_daa_score: u64) -> Self {
        Self { virtual_daa_score }
    }
}

use jio_consensus_core::acceptance_data::AcceptanceData;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VirtualChainChangedNotification {
    pub added_chain_block_hashes: Arc<Vec<Hash>>,
    pub removed_chain_block_hashes: Arc<Vec<Hash>>,
    pub added_chain_blocks_acceptance_data: Arc<Vec<Arc<AcceptanceData>>>,
}

impl VirtualChainChangedNotification {
    pub fn new(
        added_chain_block_hashes: Arc<Vec<Hash>>,
        removed_chain_block_hashes: Arc<Vec<Hash>>,
        added_chain_blocks_acceptance_data: Arc<Vec<Arc<AcceptanceData>>>,
    ) -> Self {
        Self {
            added_chain_block_hashes,
            removed_chain_block_hashes,
            added_chain_blocks_acceptance_data,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Notification {
    BlockAdded(BlockAddedNotification),
    SinkBlueScoreChanged(SinkBlueScoreChangedNotification),
    UtxosChanged(UtxosChangedNotification),
    VirtualDaaScoreChanged(VirtualDaaScoreChangedNotification),
    VirtualChainChanged(VirtualChainChangedNotification),
}
