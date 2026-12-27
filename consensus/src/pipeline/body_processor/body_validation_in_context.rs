//! Contextual block body validation (coinbase subsidy bounds & PQ-weighted block mass).

use jio_consensus_core::block::Block;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::constants::MAX_SOMPI;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::coinbase::CoinbaseError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::mass::calc_tx_compute_mass_pq;

use crate::errors::ConsensusError;
use crate::processes::coinbase::{calc_block_subsidy, validate_coinbase_transaction};

/// Validates coinbase reward bounds (including `MAX_SOMPI` cap on all blocks)
/// and total block compute mass with PQ `SigOpWeight` billing.
pub fn validate_body_in_context(block: &Block, params: &Params) -> Result<(), ConsensusError> {
    let coinbase_tx = block
        .transactions
        .first()
        .ok_or_else(|| ConsensusCoreError::from(BlockError::EmptyTransactions))?;

    let coinbase_total = coinbase_tx
        .outputs
        .iter()
        .try_fold(0_u64, |acc, out| acc.checked_add(out.value))
        .ok_or(ConsensusError::Core(ConsensusCoreError::Coinbase(
            CoinbaseError::RewardOverflow,
        )))?;
    if coinbase_total > MAX_SOMPI {
        return Err(ConsensusError::Core(ConsensusCoreError::Coinbase(
            CoinbaseError::RewardAboveMax {
                got: coinbase_total,
                max: MAX_SOMPI,
            },
        )));
    }

    let base_subsidy = calc_block_subsidy(params, block.header.daa_score);
    // Exact fee sum is enforced in VirtualProcessor once UTXOs are populated;
    // when a block has only the coinbase tx, no fees can be claimed.
    let max_reward = if block.transactions.len() == 1 {
        base_subsidy.min(MAX_SOMPI)
    } else {
        MAX_SOMPI
    };
    validate_coinbase_transaction(coinbase_tx, block.header.blue_score, max_reward)
        .map_err(|e| ConsensusError::Core(ConsensusCoreError::Coinbase(e)))?;

    let mut total_mass = 0_u64;
    for tx in &block.transactions {
        total_mass = total_mass.saturating_add(calc_tx_compute_mass_pq(tx));
    }
    if total_mass > params.max_block_mass {
        return Err(ConsensusCoreError::from(BlockError::ExcessiveBlockMass {
            actual: total_mass,
            max: params.max_block_mass,
        })
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::config::params::MAINNET_PARAMS;
    use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
    use jio_consensus_core::header::Header;
    use jio_consensus_core::mass::{SigOpWeight, calc_tx_compute_mass, calc_tx_compute_mass_pq};
    use jio_consensus_core::subnets::SubnetworkId;
    use jio_consensus_core::tx::{
        ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
    };
    use jio_hashes::Hash;

    use super::*;

    fn test_coinbase(blue_score: u64, value: u64) -> Transaction {
        let mut payload = Vec::with_capacity(19);
        payload.extend_from_slice(&blue_score.to_le_bytes());
        payload.extend_from_slice(&value.to_le_bytes());
        payload.extend_from_slice(&0_u16.to_le_bytes());
        payload.push(0_u8);
        Transaction::new(
            TX_VERSION,
            Vec::new(),
            vec![TransactionOutput::new(
                value,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::COINBASE,
            0,
            payload,
        )
    }

    #[test]
    fn pq_sigop_weight_prevents_slh_dsa_mass_underpricing() {
        let mut params = MAINNET_PARAMS;
        let mut sig_script = Vec::with_capacity(2 + 7_856 + 32);
        sig_script.push(0x01); // sighash type
        sig_script.push(0x03); // SigAlgorithm::SlhDsaShake128s
        sig_script.resize(2 + 7_856 + 32, 0x42);

        // Attacker declares sig_op_count = 0 (or 1) to try to underprice SLH-DSA-SHAKE-128s.
        let pq_tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(1), 0),
                sig_script,
                0,
                0,
            )],
            vec![TransactionOutput::new(
                1_000,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );

        let classical_mass = calc_tx_compute_mass(&pq_tx);
        let pq_mass = calc_tx_compute_mass_pq(&pq_tx);
        assert_eq!(
            pq_mass,
            classical_mass + SigOpWeight::SlhDsaShake128s.mass_units()
        );

        // Set max_block_mass between classical_mass+cb and pq_mass so classical would pass
        // while PQ-weighted validation rejects it.
        let cb = test_coinbase(1, 33_500_000_000);
        let cb_mass = calc_tx_compute_mass_pq(&cb);
        params.max_block_mass = cb_mass + classical_mass + 1_000;

        let hdr = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::from_u64_word(99)]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            0,
            0.into(),
            1,
            Hash::ZERO,
        );
        let block = Block::new(hdr, vec![cb, pq_tx]);
        assert!(matches!(
            validate_body_in_context(&block, &params),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::ExcessiveBlockMass { .. }
            )))
        ));
    }

    #[test]
    fn coinbase_over_max_sompi_rejected_even_with_multiple_txs() {
        let params = MAINNET_PARAMS;
        let cb = test_coinbase(1, MAX_SOMPI + 1);
        let extra = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(1), 0),
                vec![0x01; 65],
                0,
                1,
            )],
            vec![TransactionOutput::new(
                1_000,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let hdr = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::from_u64_word(99)]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            0,
            0.into(),
            1,
            Hash::ZERO,
        );
        let block = Block::new(hdr, vec![cb, extra]);
        assert_eq!(
            validate_body_in_context(&block, &params),
            Err(ConsensusError::Core(ConsensusCoreError::Coinbase(
                CoinbaseError::RewardAboveMax {
                    got: MAX_SOMPI + 1,
                    max: MAX_SOMPI,
                }
            )))
        );
    }
}
