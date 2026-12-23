//! Control interface over a [`crate::consensus::ConsensusEngine`].

use jio_consensus_core::block::Block;
use jio_consensus_core::blockstatus::BlockStatus;
use jio_database::KeyValueStore;
use jio_hashes::Hash;

use crate::consensus::ConsensusEngine;
use crate::errors::ConsensusError;
use crate::model::stores::virtual_state::VirtualState;

/// Trait abstracting consensus read/write operations for managers and tests.
pub trait ConsensusCtl: Send + Sync {
    fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusError>;
    fn submit_block(&self, block: &Block) -> Result<Hash, ConsensusError>;
    fn get_tips(&self) -> Result<Vec<Hash>, ConsensusError>;
    fn get_virtual_state(&self) -> Result<Option<VirtualState>, ConsensusError>;
    fn get_block_status(&self, hash: Hash) -> Result<Option<BlockStatus>, ConsensusError>;
}

impl<S: KeyValueStore> ConsensusCtl for ConsensusEngine<S> {
    fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusError> {
        self.has_block(hash)
    }

    fn submit_block(&self, block: &Block) -> Result<Hash, ConsensusError> {
        self.submit_block(block)
    }

    fn get_tips(&self) -> Result<Vec<Hash>, ConsensusError> {
        self.get_tips()
    }

    fn get_virtual_state(&self) -> Result<Option<VirtualState>, ConsensusError> {
        self.get_virtual_state()
    }

    fn get_block_status(&self, hash: Hash) -> Result<Option<BlockStatus>, ConsensusError> {
        self.get_block_status(hash)
    }
}
