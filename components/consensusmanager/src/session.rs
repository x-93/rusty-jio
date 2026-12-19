use std::sync::Arc;

use jio_consensus::consensus::ConsensusEngine;
use jio_consensus::errors::ConsensusError;
use jio_consensus_core::block::Block;
use jio_database::KeyValueStore;
use jio_hashes::Hash;

/// Scoped consensus session handle for pipelined validation or RPC queries.
pub struct ConsensusSession<S: KeyValueStore> {
    engine: Arc<ConsensusEngine<S>>,
}

impl<S: KeyValueStore> ConsensusSession<S> {
    pub fn new(engine: Arc<ConsensusEngine<S>>) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &ConsensusEngine<S> {
        &self.engine
    }

    pub fn submit_block(&self, block: &Block) -> Result<Hash, ConsensusError> {
        self.engine.submit_block(block)
    }
}
