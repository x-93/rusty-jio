//! Block body processor pipeline stage.

use jio_consensus_core::block::Block;
use jio_consensus_core::config::params::Params;
use jio_database::db::KeyValueStore;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::pipeline::body_processor::body_validation_in_context::validate_body_in_context;
use crate::pipeline::body_processor::body_validation_in_isolation::validate_body_in_isolation;

/// Validates block transactions in isolation & context and persists block bodies.
pub struct BlockBodyProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
}

impl<'a, S: KeyValueStore> BlockBodyProcessor<'a, S> {
    pub const fn new(storage: &'a ConsensusStorage<S>, params: &'a Params) -> Self {
        Self { storage, params }
    }

    /// Validates `block` body and records its transactions in `block_txs`.
    pub fn process_body(&self, block: &Block) -> Result<(), ConsensusError> {
        validate_body_in_isolation(block)?;
        validate_body_in_context(block, self.params)?;
        self.storage
            .block_txs
            .insert(block.header.hash, &block.transactions)?;
        Ok(())
    }
}
