//! UTXO-populated transaction validation (value conservation, coinbase maturity, and PQ script verification).

use jio_consensus_core::constants::MAX_SOMPI;
use jio_consensus_core::hashing::sighash::{SigHashReusedValues, calc_signature_hash};
use jio_consensus_core::hashing::sighash_type::SigHashType;
use jio_consensus_core::tx::VerifiableTransaction;
use jio_txscript::{ScriptClass, SigAlgorithm, verify_pq_signature};

use crate::processes::transaction_validator::errors::TxValidationError;

/// Validates a transaction populated with UTXO entries, returning the paid fee in sompi.
pub fn validate_populated_transaction(
    verifiable_tx: &impl VerifiableTransaction,
    block_daa_score: u64,
    coinbase_maturity: u64,
) -> Result<u64, TxValidationError> {
    let tx = verifiable_tx.tx();
    if tx.is_coinbase() {
        return Ok(0);
    }

    let entries = verifiable_tx.entries();
    if entries.len() != tx.inputs.len() {
        return Err(jio_consensus_core::errors::tx::TxError::MismatchedInputEntries.into());
    }

    let mut total_in = 0_u64;
    let mut reused = SigHashReusedValues::new();
    for (idx, (input, entry)) in tx.inputs.iter().zip(entries.iter()).enumerate() {
        if entry.is_coinbase
            && block_daa_score < entry.block_daa_score.saturating_add(coinbase_maturity)
        {
            return Err(TxValidationError::CoinbaseMaturity {
                utxo_daa_score: entry.block_daa_score,
                block_daa_score,
                maturity: coinbase_maturity,
            });
        }

        total_in = total_in
            .checked_add(entry.amount)
            .ok_or(TxValidationError::AmountOutOfRange)?;
        if total_in > MAX_SOMPI {
            return Err(TxValidationError::AmountOutOfRange);
        }

        // Verify PQ/hybrid signature when signature_script encodes `(sighash_byte || sig || pk)`
        // for recognized direct-key script classes (`PubKeyMLDSA`, `PubKeySLHDSA`).
        if let ScriptClass::PubKeyMLDSA = ScriptClass::from_script(entry.script_public_key.script())
            && input.signature_script.len() > 2
        {
            let sighash_byte = input.signature_script[0];
            let hash_type = SigHashType::from_u8(sighash_byte).unwrap_or(SigHashType::All);
            let sighash = calc_signature_hash(verifiable_tx, idx, hash_type, &mut reused)?;
            let pk = &entry.script_public_key.script()[1..entry.script_public_key.len() - 1];
            let sig = &input.signature_script[1..];
            verify_pq_signature(SigAlgorithm::MlDsa65, pk, sig, &sighash)?;
        }
    }

    let mut total_out = 0_u64;
    for output in &tx.outputs {
        total_out = total_out
            .checked_add(output.value)
            .ok_or(TxValidationError::AmountOutOfRange)?;
    }

    if total_in < total_out {
        return Err(TxValidationError::InsufficientInputAmount {
            input: total_in,
            output: total_out,
        });
    }

    Ok(total_in - total_out)
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::constants::TX_VERSION;
    use jio_consensus_core::subnets::SubnetworkId;
    use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
    use jio_consensus_core::tx::{
        PopulatedTransaction, Transaction, TransactionInput, TransactionOutpoint,
        TransactionOutput, UtxoEntry,
    };
    use jio_hashes::Hash;

    use super::*;

    #[test]
    fn populated_tx_validates_fee_and_coinbase_maturity() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(1), 0),
                Vec::new(),
                0,
                1,
            )],
            vec![TransactionOutput::new(9_000, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );

        let immature =
            PopulatedTransaction::try_new(&tx, vec![UtxoEntry::new(10_000, spk.clone(), 50, true)])
                .expect("populated");
        assert!(matches!(
            validate_populated_transaction(&immature, 100, 100),
            Err(TxValidationError::CoinbaseMaturity { .. })
        ));

        let mature =
            PopulatedTransaction::try_new(&tx, vec![UtxoEntry::new(10_000, spk, 50, true)])
                .expect("populated");
        assert_eq!(validate_populated_transaction(&mature, 150, 100), Ok(1_000));
    }
}
