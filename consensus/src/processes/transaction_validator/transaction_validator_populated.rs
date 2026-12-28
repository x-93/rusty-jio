//! UTXO-populated transaction validation (value conservation, coinbase maturity, and PQ script verification).

use jio_consensus_core::constants::MAX_SOMPI;
use jio_consensus_core::hashing::sighash::{SigHashReusedValues, calc_signature_hash};
use jio_consensus_core::hashing::sighash_type::SigHashType;
use jio_consensus_core::tx::VerifiableTransaction;
use jio_txscript::{ScriptClass, ScriptEngine, SigAlgorithm, TxScriptError, verify_pq_signature};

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

        verify_input_script(verifiable_tx, idx, input, entry, &mut reused)?;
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

fn verify_input_script(
    verifiable_tx: &impl VerifiableTransaction,
    idx: usize,
    input: &jio_consensus_core::tx::TransactionInput,
    entry: &jio_consensus_core::tx::UtxoEntry,
    reused: &mut SigHashReusedValues,
) -> Result<(), TxValidationError> {
    let spk = entry.script_public_key.script();
    let script_class = ScriptClass::from_script(spk);
    let (&sighash_byte, rest) = input
        .signature_script
        .split_first()
        .ok_or(TxScriptError::InvalidScript)?;
    let hash_type = SigHashType::from_u8(sighash_byte).map_err(|_| TxScriptError::InvalidScript)?;
    let sighash = calc_signature_hash(verifiable_tx, idx, hash_type, reused)?;

    match script_class {
        ScriptClass::PubKey => {
            let pk = match spk.len() {
                34 => spk.get(1..33).ok_or(TxScriptError::InvalidScript)?,
                35 => spk.get(2..34).ok_or(TxScriptError::InvalidScript)?,
                _ => return Err(TxScriptError::InvalidScript.into()),
            };
            verify_pq_signature(SigAlgorithm::Secp256k1, pk, rest, &sighash)?;
        }
        ScriptClass::PubKeyMLDSA => {
            let end = spk
                .len()
                .checked_sub(1)
                .ok_or(TxScriptError::InvalidScript)?;
            let pk = spk.get(1..end).ok_or(TxScriptError::InvalidScript)?;
            verify_pq_signature(SigAlgorithm::MlDsa65, pk, rest, &sighash)?;
        }
        ScriptClass::PubKeySLHDSA => {
            let end = spk
                .len()
                .checked_sub(1)
                .ok_or(TxScriptError::InvalidScript)?;
            let pk = spk.get(1..end).ok_or(TxScriptError::InvalidScript)?;
            verify_pq_signature(SigAlgorithm::SlhDsaShake128s, pk, rest, &sighash)?;
        }
        ScriptClass::PubKeyHashPQ | ScriptClass::PubKeyHybrid => {
            let (&alg_byte, sig_and_pk) = rest.split_first().ok_or(TxScriptError::InvalidScript)?;
            let alg = SigAlgorithm::try_from(alg_byte)?;
            let (sig_len, pk_len) = match alg {
                SigAlgorithm::Secp256k1 => (64, 32),
                SigAlgorithm::MlDsa65 => (3_309, 1_952),
                SigAlgorithm::SlhDsaShake128s => (7_856, 32),
                SigAlgorithm::HybridSecpMlDsa65 => (64 + 3_309, 32 + 1_952),
            };
            if sig_and_pk.len() != sig_len + pk_len {
                return Err(TxScriptError::InvalidSignatureLength {
                    expected: sig_len + pk_len,
                    actual: sig_and_pk.len(),
                }
                .into());
            }
            let (sig, pk) = sig_and_pk.split_at(sig_len);
            let expected_hash = spk.get(1..33).ok_or(TxScriptError::InvalidScript)?;
            if blake3::hash(pk).as_bytes() != expected_hash {
                return Err(TxScriptError::SignatureVerificationFailed.into());
            }
            verify_pq_signature(alg, pk, sig, &sighash)?;
        }
        ScriptClass::ScriptHash => {
            let mut engine = ScriptEngine::new();
            engine.execute(rest, spk, &sighash)?;
        }
        ScriptClass::NonStandard => {
            return Err(TxScriptError::InvalidScript.into());
        }
    }
    Ok(())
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
        use k256::schnorr::signature::Signer as _;

        let sk = k256::schnorr::SigningKey::from_slice(&[0x11_u8; 32]).expect("secp key");
        let vk = sk.verifying_key();
        let mut spk_bytes = Vec::with_capacity(34);
        spk_bytes.push(0x20);
        spk_bytes.extend_from_slice(&vk.to_bytes());
        spk_bytes.push(0xac);
        let spk = ScriptPublicKey::new(0, spk_bytes);

        let mut tx = Transaction::new(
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

        let unsigned =
            PopulatedTransaction::try_new(&tx, vec![UtxoEntry::new(10_000, spk.clone(), 50, true)])
                .expect("populated");
        assert_eq!(
            validate_populated_transaction(&unsigned, 150, 100),
            Err(TxValidationError::Script(TxScriptError::InvalidScript))
        );

        let mut reused = SigHashReusedValues::new();
        let sighash =
            calc_signature_hash(&unsigned, 0, SigHashType::All, &mut reused).expect("sighash");
        let sig = sk.sign(sighash.as_ref());
        let mut sig_script = Vec::with_capacity(65);
        sig_script.push(SigHashType::All.to_u8());
        sig_script.extend_from_slice(&sig.to_bytes());
        tx.inputs[0].signature_script = sig_script;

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

    #[test]
    fn rejects_malformed_and_short_script_slices_without_panicking() {
        let tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(1), 0),
                vec![SigHashType::All.to_u8()],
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
        // Short / malformed PubKey, empty, and truncated scripts must return Err (no slice panic).
        for bad_script in [
            vec![],
            vec![0x20, 0xaa, 0xac],
            vec![0x76, 0xa9],
            vec![0x00, 0xac],
        ] {
            let pop = PopulatedTransaction::try_new(
                &tx,
                vec![UtxoEntry::new(
                    10_000,
                    ScriptPublicKey::new(0, bad_script),
                    0,
                    false,
                )],
            )
            .expect("populated");
            assert!(validate_populated_transaction(&pop, 200, 100).is_err());
        }
    }
}
