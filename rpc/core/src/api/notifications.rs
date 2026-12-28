use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::block::Block;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

/// RPC push notifications emitted by `jiopad`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum Notification {
    BlockAdded {
        block: Box<Block>,
    },
    VirtualDaaScoreChanged {
        virtual_daa_score: u64,
    },
    VirtualChainChanged {
        added_chain_block_hashes: Vec<Hash>,
        removed_chain_block_hashes: Vec<Hash>,
    },
}
