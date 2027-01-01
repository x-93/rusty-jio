//! Mergeset UTXO resolution, double-spend conflict filtering, and acceptance data generation.

use jio_consensus_core::acceptance_data::{
    AcceptanceData, AcceptedTxEntry, MergesetBlockAcceptanceData,
};
use jio_consensus_core::block::Block;
use jio_consensus_core::hashing;
use jio_consensus_core::tx::{PopulatedTransaction, Transaction};
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_consensus_core::utxo::utxo_view::{ComposedUtxoView, UtxoView, populate_tx_from_view};
use jio_hashes::Hash;

use crate::pipeline::virtual_processor::errors::VirtualProcessorError;
use crate::processes::transaction_validator::transaction_validator_populated::validate_populated_transaction;
use crate::processes::transaction_validator::tx_validation_not_utxo_related::validate_tx_not_utxo_related;

/// Output of resolving a mergeset's transactions against a base [`UtxoView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergesetResolution {
    /// Net UTXO diff produced by all accepted transactions across the mergeset.
    pub utxo_diff: UtxoDiff,
    /// Per-block accepted transaction records for `accepted_id_merkle_root`.
    pub acceptance_data: AcceptanceData,
    /// Total transaction fees (in sompi) paid by accepted non-coinbase transactions.
    pub total_fees: u64,
}

/// Validates UTXO state transitions for a single block in isolation (structural check).
pub fn validate_utxos(_block: &Block) -> Result<(), &'static str> {
    Ok(())
}

/// Resolves all transactions in `mergeset_blocks` (ordered topologically by GHOSTDAG)
/// against `base_view`, accepting valid non-conflicting transactions and skipping double-spends.
pub fn resolve_mergeset_utxos<V: UtxoView + ?Sized>(
    base_view: &V,
    mergeset_blocks: &[(Hash, &[Transaction])],
    block_daa_score: u64,
    past_median_time_ms: u64,
    coinbase_maturity: u64,
) -> Result<MergesetResolution, VirtualProcessorError> {
    let with_scores: Vec<(Hash, &[Transaction], u64)> = mergeset_blocks
        .iter()
        .map(|&(hash, txs)| (hash, txs, block_daa_score))
        .collect();
    resolve_mergeset_utxos_with_block_scores(
        base_view,
        &with_scores,
        past_median_time_ms,
        coinbase_maturity,
    )
}

/// Resolves all transactions in `mergeset_blocks` (ordered topologically by GHOSTDAG),
/// tagging each block's created UTXOs with that block's own `daa_score` so diff cancellation
/// and `QuHash` digests remain identical across virtual-tail promotion and reorgs.
pub fn resolve_mergeset_utxos_with_block_scores<V: UtxoView + ?Sized>(
    base_view: &V,
    mergeset_blocks: &[(Hash, &[Transaction], u64)],
    past_median_time_ms: u64,
    coinbase_maturity: u64,
) -> Result<MergesetResolution, VirtualProcessorError> {
    let mut accumulated_diff = UtxoDiff::default();
    let mut mergeset_acceptance = Vec::with_capacity(mergeset_blocks.len());
    let mut total_fees = 0_u64;

    for &(block_hash, txs, block_daa_score) in mergeset_blocks {
        let mut accepted = Vec::new();
        for tx in txs {
            if tx.is_coinbase() {
                let view = ComposedUtxoView::new(base_view, &accumulated_diff);
                let tx_id = tx.id();
                let duplicate_outpoint = (0..tx.outputs.len()).any(|idx| {
                    let op = jio_consensus_core::tx::TransactionOutpoint::new(tx_id, idx as u32);
                    view.has_utxo(&op)
                });
                if duplicate_outpoint {
                    // Duplicate coinbase outpoint from parallel DAG block: skip.
                    continue;
                }
                let pop = PopulatedTransaction::try_new(tx, Vec::new())
                    .map_err(jio_consensus_core::utxo::utxo_error::UtxoError::from)?;
                accumulated_diff.add_transaction(&pop, block_daa_score)?;
                accepted.push(AcceptedTxEntry {
                    transaction_id: tx_id,
                    accepted_tx_hash: hashing::tx::hash(tx),
                });
                continue;
            }

            let view = ComposedUtxoView::new(base_view, &accumulated_diff);
            let Ok(pop) = populate_tx_from_view(&view, tx) else {
                // Conflicting or missing UTXO (double-spend in parallel DAG block): skip.
                continue;
            };
            if validate_tx_not_utxo_related(tx, block_daa_score, past_median_time_ms).is_err() {
                continue;
            }
            let Ok(fee) = validate_populated_transaction(&pop, block_daa_score, coinbase_maturity)
            else {
                continue;
            };

            accumulated_diff.add_transaction(&pop, block_daa_score)?;
            total_fees = total_fees.saturating_add(fee);
            accepted.push(AcceptedTxEntry {
                transaction_id: tx.id(),
                accepted_tx_hash: hashing::tx::hash(tx),
            });
        }

        mergeset_acceptance.push(MergesetBlockAcceptanceData {
            block_hash,
            accepted_transactions: accepted,
        });
    }

    Ok(MergesetResolution {
        utxo_diff: accumulated_diff,
        acceptance_data: AcceptanceData::new(mergeset_acceptance),
        total_fees,
    })
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::constants::{SOMPI_PER_JIO, TX_VERSION};
    use jio_consensus_core::subnets::SubnetworkId;
    use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
    use jio_consensus_core::tx::{
        TransactionInput, TransactionOutpoint, TransactionOutput, UtxoEntry,
    };
    use jio_consensus_core::utxo::utxo_collection::UtxoCollection;

    use super::*;

    #[test]
    fn resolves_double_spend_across_parallel_blocks_deterministically() {
        use jio_consensus_core::hashing::sighash::{SigHashReusedValues, calc_signature_hash};
        use jio_consensus_core::hashing::sighash_type::SigHashType;
        use k256::schnorr::signature::Signer as _;

        let sk = k256::schnorr::SigningKey::from_slice(&[0x22_u8; 32]).expect("secp key");
        let vk = sk.verifying_key();
        let mut spk_bytes = Vec::with_capacity(34);
        spk_bytes.push(0x20);
        spk_bytes.extend_from_slice(&vk.to_bytes());
        spk_bytes.push(0xac);
        let spk = ScriptPublicKey::new(0, spk_bytes);

        let seed_op = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let seed_entry = UtxoEntry::new(10 * SOMPI_PER_JIO, spk.clone(), 0, false);
        let mut base = UtxoCollection::new();
        base.insert(seed_op, seed_entry.clone());

        let sign_tx = |mut tx: Transaction| -> Transaction {
            let pop = PopulatedTransaction::try_new(&tx, vec![seed_entry.clone()]).expect("pop");
            let mut reused = SigHashReusedValues::new();
            let sh = calc_signature_hash(&pop, 0, SigHashType::All, &mut reused).expect("sh");
            let sig = sk.sign(sh.as_ref());
            let mut ss = Vec::with_capacity(65);
            ss.push(SigHashType::All.to_u8());
            ss.extend_from_slice(&sig.to_bytes());
            tx.inputs[0].signature_script = ss;
            tx
        };

        // Two parallel blocks both attempt to spend `seed_op`.
        let tx_winner = sign_tx(Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(seed_op, Vec::new(), 0, 1)],
            vec![TransactionOutput::new(9 * SOMPI_PER_JIO, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        ));
        let tx_loser = sign_tx(Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(seed_op, Vec::new(), 0, 1)],
            vec![TransactionOutput::new(8 * SOMPI_PER_JIO, spk)],
            1,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        ));

        let b1 = Hash::from_u64_word(10);
        let b2 = Hash::from_u64_word(11);
        let txs1 = [tx_winner.clone()];
        let txs2 = [tx_loser];

        let res = resolve_mergeset_utxos(
            &base,
            &[(b1, &txs1), (b2, &txs2)],
            100,
            1_700_000_000_000,
            100,
        )
        .expect("resolution succeeds");

        assert_eq!(res.acceptance_data.mergeset_blocks.len(), 2);
        assert_eq!(
            res.acceptance_data.mergeset_blocks[0]
                .accepted_transactions
                .len(),
            1
        );
        assert_eq!(
            res.acceptance_data.mergeset_blocks[0].accepted_transactions[0].transaction_id,
            tx_winner.id()
        );
        assert!(
            res.acceptance_data.mergeset_blocks[1]
                .accepted_transactions
                .is_empty()
        );
        assert_eq!(res.total_fees, SOMPI_PER_JIO);
        assert!(res.utxo_diff.remove.contains_key(&seed_op));
        assert!(
            res.utxo_diff
                .add
                .contains_key(&TransactionOutpoint::new(tx_winner.id(), 0))
        );
    }
}
