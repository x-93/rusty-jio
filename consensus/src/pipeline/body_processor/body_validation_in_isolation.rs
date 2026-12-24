//! Context-free block body validation: merkle root, coinbase placement, and isolated tx checks.

use std::collections::HashSet;

use jio_consensus_core::block::Block;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::errors::tx::TxError;

use crate::errors::ConsensusError;
use crate::processes::transaction_validator::tx_validation_in_isolation::validate_tx_in_isolation;

pub fn validate_body_in_isolation(block: &Block) -> Result<(), ConsensusError> {
    let Some((first, rest)) = block.transactions.split_first() else {
        return Err(ConsensusCoreError::from(BlockError::EmptyTransactions).into());
    };
    if !first.is_coinbase() {
        return Err(ConsensusCoreError::from(BlockError::EmptyTransactions).into());
    }
    if !block.verify_merkle_root() {
        return Err(ConsensusCoreError::from(BlockError::InvalidMerkleRoot).into());
    }

    let mut seen = HashSet::with_capacity(block.transactions.len());
    seen.insert(first.id());
    validate_tx_in_isolation(first)?;

    for tx in rest {
        if tx.is_coinbase() {
            return Err(ConsensusCoreError::from(TxError::NoInputs).into());
        }
        let id = tx.id();
        if !seen.insert(id) {
            return Err(ConsensusCoreError::from(BlockError::DuplicateTransaction(id)).into());
        }
        validate_tx_in_isolation(tx)?;
    }
    Ok(())
}
