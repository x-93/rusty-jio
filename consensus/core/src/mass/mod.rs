//! Transaction and block mass calculation helpers including KIP-0009 storage mass and PQ weights.

use crate::constants::STORAGE_MASS_PARAMETER;
use crate::errors::tx::TxError;
use crate::tx::{Transaction, VerifiableTransaction};

/// Mass units charged per serialized transaction byte.
pub const MASS_PER_TX_BYTE: u64 = 1;

/// Mass units charged per script public key byte.
pub const MASS_PER_SCRIPT_PUB_KEY_BYTE: u64 = 10;

/// Mass units charged per classical signature operation.
pub const MASS_PER_SIG_OP: u64 = 1_000;

/// Signature verification weight class used to price CPU verification cost in block mass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigOpWeight {
    /// Classical Schnorr/ECDSA verification.
    Classical,
    /// NIST FIPS 204 ML-DSA-65 verification.
    MlDsa65,
    /// Fail-closed Hybrid (Schnorr + ML-DSA-65) verification.
    HybridSecpMlDsa65,
    /// NIST FIPS 205 SLH-DSA-SHAKE-128s verification (higher hash-tree CPU cost).
    SlhDsaShake128s,
}

impl SigOpWeight {
    /// Returns the mass units charged per signature verification of this class.
    pub const fn mass_units(self) -> u64 {
        match self {
            Self::Classical => 1_000,
            Self::MlDsa65 => 1_500,
            Self::HybridSecpMlDsa65 => 2_000,
            Self::SlhDsaShake128s => 16_000,
        }
    }
}

/// Estimates the canonical serialized byte length of a [`Transaction`].
pub fn tx_estimated_serialized_size(tx: &Transaction) -> u64 {
    // version(2) + inputs_len(8) + outputs_len(8) + lock_time(8) + subnetwork_id(20) + gas(8) + payload_len(8)
    let mut size: u64 = 2 + 8 + 8 + 8 + 20 + 8 + 8;
    size = size.saturating_add(u64::try_from(tx.payload.len()).unwrap_or(u64::MAX));
    for input in &tx.inputs {
        // outpoint(36) + sig_script_len(8) + sig_script + sequence(8) + sig_op_count(1)
        let input_size = 36_u64
            .saturating_add(8)
            .saturating_add(u64::try_from(input.signature_script.len()).unwrap_or(u64::MAX))
            .saturating_add(8)
            .saturating_add(1);
        size = size.saturating_add(input_size);
    }
    for output in &tx.outputs {
        // value(8) + spk_version(2) + spk_len(8) + spk_script
        let output_size = 8_u64
            .saturating_add(2)
            .saturating_add(8)
            .saturating_add(u64::try_from(output.script_public_key.len()).unwrap_or(u64::MAX));
        size = size.saturating_add(output_size);
    }
    size
}

/// Computes compute mass (serialized size + script public key bytes + declared sigops).
pub fn calc_tx_compute_mass(tx: &Transaction) -> u64 {
    let size_mass = tx_estimated_serialized_size(tx).saturating_mul(MASS_PER_TX_BYTE);
    let spk_bytes_mass = tx.outputs.iter().fold(0_u64, |acc, out| {
        let len = u64::try_from(out.script_public_key.len()).unwrap_or(u64::MAX);
        acc.saturating_add(
            len.saturating_add(2)
                .saturating_mul(MASS_PER_SCRIPT_PUB_KEY_BYTE),
        )
    });
    let sig_op_mass = tx.inputs.iter().fold(0_u64, |acc, input| {
        acc.saturating_add(u64::from(input.sig_op_count).saturating_mul(MASS_PER_SIG_OP))
    });
    size_mass
        .saturating_add(spk_bytes_mass)
        .saturating_add(sig_op_mass)
}

/// Alias for [`calc_tx_compute_mass`].
pub fn calc_tx_mass(tx: &Transaction) -> u64 {
    calc_tx_compute_mass(tx)
}

/// Computes compute mass substituting explicit PQ [`SigOpWeight`] classes for signature operations.
pub fn calc_tx_mass_with_sigops(tx: &Transaction, sigops: &[SigOpWeight]) -> u64 {
    let size_mass = tx_estimated_serialized_size(tx).saturating_mul(MASS_PER_TX_BYTE);
    let spk_bytes_mass = tx.outputs.iter().fold(0_u64, |acc, out| {
        let len = u64::try_from(out.script_public_key.len()).unwrap_or(u64::MAX);
        acc.saturating_add(
            len.saturating_add(2)
                .saturating_mul(MASS_PER_SCRIPT_PUB_KEY_BYTE),
        )
    });
    let pq_sigop_mass = sigops
        .iter()
        .fold(0_u64, |acc, w| acc.saturating_add(w.mass_units()));
    size_mass
        .saturating_add(spk_bytes_mass)
        .saturating_add(pq_sigop_mass)
}

/// Computes KIP-0009 storage mass using `storage_mass_parameter` (typically [`STORAGE_MASS_PARAMETER`]).
///
/// Penalizes dust/small-output fan-out while leaving single-output UTXO consolidations unpenalized.
/// Returns `Ok(0)` for coinbase transactions.
pub fn calc_tx_storage_mass(
    verifiable_tx: &impl VerifiableTransaction,
    storage_mass_parameter: u64,
) -> Result<u64, TxError> {
    let tx = verifiable_tx.tx();
    if tx.is_coinbase() {
        return Ok(0);
    }

    let c = u128::from(storage_mass_parameter);
    let mut harmonic_outs: u128 = 0;
    for output in &tx.outputs {
        if output.value == 0 {
            return Err(TxError::ZeroValue);
        }
        harmonic_outs = harmonic_outs.saturating_add(c / u128::from(output.value));
    }

    let entries = verifiable_tx.entries();
    if entries.len() != tx.inputs.len() {
        return Err(TxError::MismatchedInputEntries);
    }
    if entries.is_empty() {
        return Err(TxError::NoInputs);
    }

    let ins_credit: u128 = if tx.outputs.len() == 1 {
        let mut sum_ins: u128 = 0;
        for entry in entries {
            if entry.amount == 0 {
                return Err(TxError::ZeroValue);
            }
            sum_ins = sum_ins.saturating_add(u128::from(entry.amount));
        }
        let n = u128::try_from(entries.len()).unwrap_or(u128::MAX);
        n.saturating_mul(n).saturating_mul(c) / sum_ins
    } else {
        let mut harmonic_ins: u128 = 0;
        for entry in entries {
            if entry.amount == 0 {
                return Err(TxError::ZeroValue);
            }
            harmonic_ins = harmonic_ins.saturating_add(c / u128::from(entry.amount));
        }
        harmonic_ins
    };

    let diff = harmonic_outs.saturating_sub(ins_credit);
    Ok(u64::try_from(diff).unwrap_or(u64::MAX))
}

/// Computes overall transaction mass `max(compute_mass, storage_mass)` using [`STORAGE_MASS_PARAMETER`].
pub fn calc_tx_overall_mass(
    verifiable_tx: &impl VerifiableTransaction,
    sigops: &[SigOpWeight],
) -> Result<u64, TxError> {
    let compute = calc_tx_mass_with_sigops(verifiable_tx.tx(), sigops);
    let storage = calc_tx_storage_mass(verifiable_tx, STORAGE_MASS_PARAMETER)?;
    Ok(compute.max(storage))
}

#[cfg(test)]
mod tests {
    use jio_hashes::Hash;

    use super::*;
    use crate::constants::{SOMPI_PER_JIO, TX_VERSION};
    use crate::subnets::SubnetworkId;
    use crate::tx::script_public_key::ScriptPublicKey;
    use crate::tx::{
        PopulatedTransaction, TransactionInput, TransactionOutpoint, TransactionOutput, UtxoEntry,
    };

    #[test]
    fn kip0009_storage_mass_rewards_consolidation_and_penalizes_dust() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let in0 = TransactionInput::new(
            TransactionOutpoint::new(Hash::from_u64_word(1), 0),
            vec![0; 64],
            0,
            1,
        );
        let in1 = TransactionInput::new(
            TransactionOutpoint::new(Hash::from_u64_word(2), 0),
            vec![0; 64],
            0,
            1,
        );

        // Consolidating two 1 JIO inputs into one 2 JIO output has zero storage mass.
        let consolidate_tx = Transaction::new(
            TX_VERSION,
            vec![in0.clone(), in1],
            vec![TransactionOutput::new(2 * SOMPI_PER_JIO, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let pop_consolidate = PopulatedTransaction::try_new(
            &consolidate_tx,
            vec![
                UtxoEntry::new(SOMPI_PER_JIO, spk.clone(), 1, false),
                UtxoEntry::new(SOMPI_PER_JIO, spk.clone(), 1, false),
            ],
        )
        .expect("populated");
        assert_eq!(
            calc_tx_storage_mass(&pop_consolidate, STORAGE_MASS_PARAMETER),
            Ok(0)
        );

        // Splitting 10 JIO into two tiny 1000-sompi dust outputs incurs heavy storage mass.
        let dust_tx = Transaction::new(
            TX_VERSION,
            vec![in0],
            vec![
                TransactionOutput::new(1_000, spk.clone()),
                TransactionOutput::new(1_000, spk.clone()),
            ],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let pop_dust = PopulatedTransaction::try_new(
            &dust_tx,
            vec![UtxoEntry::new(10 * SOMPI_PER_JIO, spk, 1, false)],
        )
        .expect("populated");
        let dust_storage =
            calc_tx_storage_mass(&pop_dust, STORAGE_MASS_PARAMETER).expect("storage mass");
        assert!(dust_storage > 1_000_000_000);
        assert!(
            calc_tx_overall_mass(&pop_dust, &[SigOpWeight::HybridSecpMlDsa65]).expect("overall")
                >= dust_storage
        );
    }
}
