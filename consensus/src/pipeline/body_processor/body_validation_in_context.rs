//! Contextual block body validation (coinbase subsidy bounds & block mass).

use jio_consensus_core::block::Block;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::mass::calc_tx_compute_mass;

use crate::errors::ConsensusError;
use crate::processes::coinbase::{calc_block_subsidy, validate_coinbase_transaction};

/// Validates coinbase reward bounds and total block compute mass.
pub fn validate_body_in_context(block: &Block, params: &Params) -> Result<(), ConsensusError> {
    let coinbase_tx = block
        .transactions
        .first()
        .ok_or_else(|| ConsensusCoreError::from(jio_consensus_core::errors::block::BlockError::EmptyTransactions))?;
    let base_subsidy = calc_block_subsidy(params, block.header.daa_score);
    // Exact fee sum is enforced in VirtualProcessor once UTXOs are populated;
    // when a block has only the coinbase tx, no fees can be claimed.
    let max_reward = if block.transactions.len() == 1 {
        base_subsidy
    } else {
        jio_consensus_core::constants::MAX_SOMPI
    };
    validate_coinbase_transaction(coinbase_tx, block.header.blue_score, max_reward)
        .map_err(|e| ConsensusError::Core(ConsensusCoreError::Coinbase(e)))?;

    let mut total_mass = 0_u64;
    for tx in &block.transactions {
        total_mass = total_mass.saturating_add(calc_tx_compute_mass(tx));
    }
    if total_mass > params.max_block_mass {
        return Err(ConsensusCoreError::from(
            jio_consensus_core::errors::block::BlockError::ExcessiveBlockMass {
                actual: total_mass,
                max: params.max_block_mass,
            },
        )
        .into());
    }
    Ok(())
}
