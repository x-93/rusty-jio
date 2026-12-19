use jio_consensus::errors::ConsensusError;
use jio_consensus_core::block::Block;
use jio_database::KeyValueStore;
use jio_hashes::Hash;

use crate::ConsensusManager;

/// Result of submitting a batch of blocks to consensus.
#[derive(Clone, Debug, Default)]
pub struct BatchReport {
    pub accepted: Vec<Hash>,
    pub duplicates: Vec<Hash>,
}

/// Helper for ordered batch ingestion of blocks (e.g., during IBD).
pub struct ConsensusBatch<'a, S: KeyValueStore> {
    manager: &'a ConsensusManager<S>,
}

impl<'a, S: KeyValueStore> ConsensusBatch<'a, S> {
    pub fn new(manager: &'a ConsensusManager<S>) -> Self {
        Self { manager }
    }

    pub fn submit_blocks(&self, blocks: &[Block]) -> Result<BatchReport, ConsensusError> {
        let mut report = BatchReport::default();
        for block in blocks {
            match self.manager.submit_block(block) {
                Ok(hash) => report.accepted.push(hash),
                Err(ConsensusError::DuplicateBlock(hash)) => report.duplicates.push(hash),
                Err(err) => return Err(err),
            }
        }
        Ok(report)
    }
}
