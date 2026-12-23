//! Context-free block body validation: merkle root and isolated tx checks.

use jio_consensus_core::block::Block;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;

use crate::errors::ConsensusError;
use crate::processes::transaction_validator::tx_validation_in_isolation::validate_tx_in_isolation;

pub fn validate_body_in_isolation(block: &Block) -> Result<(), ConsensusError> {
    if !block.verify_merkle_root() {
        return Err(ConsensusCoreError::from(BlockError::InvalidMerkleRoot).into());
    }
    for tx in &block.transactions {
        validate_tx_in_isolation(tx)?;
    }
    Ok(())
}
