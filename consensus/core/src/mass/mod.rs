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

/// Wire signature-script lengths for classical & post-quantum signature weight billing.
const RAW_SECP256K1_SIG_SCRIPT_LEN: usize = 1 + 64;
const RAW_SECP256K1_ALT_SIG_SCRIPT_LEN: usize = 1 + 65;
const RAW_MLDSA65_SIG_SCRIPT_LEN: usize = 1 + 3_309;
const RAW_SLHDSA128S_SIG_SCRIPT_LEN: usize = 1 + 7_856;
const PQ_HASH_SECP256K1_SIG_SCRIPT_LEN: usize = 2 + 64 + 32;
const PQ_HASH_MLDSA65_SIG_SCRIPT_LEN: usize = 2 + 3_309 + 1_952;
const PQ_HASH_SLHDSA128S_SIG_SCRIPT_LEN: usize = 2 + 7_856 + 32;
const PQ_HASH_HYBRID_SIG_SCRIPT_LEN: usize = 2 + 64 + 3_309 + 32 + 1_952;

const SIG_ALG_SECP256K1: u8 = 0x01;
const SIG_ALG_MLDSA65: u8 = 0x02;
const SIG_ALG_SLHDSA128S: u8 = 0x03;
const SIG_ALG_HYBRID_SECP_MLDSA65: u8 = 0x04;

/// Script push-data and signature-verification opcode constants matching `jio-txscript`.
const OP_0: u8 = 0x00;
const OP_PUSHDATA1: u8 = 0x4c;
const OP_PUSHDATA2: u8 = 0x4d;
const OP_PUSHDATA4: u8 = 0x4e;
const OP_CHECKSIG: u8 = 0xac;
const OP_CHECK_SIG_PQ: u8 = 0xb0;
const OP_CHECK_SIG_HYBRID: u8 = 0xb1;
const OP_CHECK_SIG_SLHDSA: u8 = 0xb2;

/// Parses an executable script while skipping push-data payloads, returning the
/// [`SigOpWeight`] for every signature-checking opcode encountered.
///
/// Malformed or truncated push-data stops scanning safely without panicking.
pub fn parse_script_sigop_weights(script: &[u8]) -> Vec<SigOpWeight> {
    let mut weights = Vec::new();
    let mut pc = 0_usize;

    while let Some(&op) = script.get(pc) {
        pc = pc.saturating_add(1);
        match op {
            OP_0 => continue,
            1..=75 => {
                let len = usize::from(op);
                let Some(end) = pc.checked_add(len).filter(|&e| e <= script.len()) else {
                    break;
                };
                pc = end;
            }
            OP_PUSHDATA1 => {
                let Some(&len_u8) = script.get(pc) else {
                    break;
                };
                pc = pc.saturating_add(1);
                let Some(end) = pc
                    .checked_add(usize::from(len_u8))
                    .filter(|&e| e <= script.len())
                else {
                    break;
                };
                pc = end;
            }
            OP_PUSHDATA2 => {
                let Some(bytes) = script.get(pc..pc.saturating_add(2)) else {
                    break;
                };
                let Ok(len_bytes) = <[u8; 2]>::try_from(bytes) else {
                    break;
                };
                pc = pc.saturating_add(2);
                let len = usize::from(u16::from_le_bytes(len_bytes));
                let Some(end) = pc.checked_add(len).filter(|&e| e <= script.len()) else {
                    break;
                };
                pc = end;
            }
            OP_PUSHDATA4 => {
                let Some(bytes) = script.get(pc..pc.saturating_add(4)) else {
                    break;
                };
                let Ok(len_bytes) = <[u8; 4]>::try_from(bytes) else {
                    break;
                };
                pc = pc.saturating_add(4);
                let Ok(len) = usize::try_from(u32::from_le_bytes(len_bytes)) else {
                    break;
                };
                let Some(end) = pc.checked_add(len).filter(|&e| e <= script.len()) else {
                    break;
                };
                pc = end;
            }
            OP_CHECKSIG => weights.push(SigOpWeight::Classical),
            OP_CHECK_SIG_PQ => weights.push(SigOpWeight::MlDsa65),
            OP_CHECK_SIG_HYBRID => weights.push(SigOpWeight::HybridSecpMlDsa65),
            OP_CHECK_SIG_SLHDSA => weights.push(SigOpWeight::SlhDsaShake128s),
            _ => continue,
        }
    }

    weights
}

/// Infers conservative [`SigOpWeight`] classes directly from a transaction's input
/// `signature_script` payloads so neither direct PQ/classical wire inputs nor `ScriptHash`
/// scripts can be underpriced via a low declared `sig_op_count` during body validation.
///
/// Known fixed-length wire signatures (`PubKey`, `PubKeyMLDSA`, `PubKeySLHDSA`,
/// `PubKeyHashPQ`, `PubKeyHybrid`) are billed by exact algorithm class so random bytes
/// inside raw signatures are never misread as opcodes. All other inputs (including
/// `ScriptHash` scripts) have the leading 1-byte `sighash_byte` stripped first — matching
/// `verify_input_script` -> `ScriptEngine::execute(&ss[1..], ...)` — and are then parsed
/// with [`parse_script_sigop_weights`] (skipping push-data payloads) and billed at
/// `max(declared_sigop_mass, parsed_opcode_mass)`.
///
/// Note on length-collision hardening: `65`/`66`/`98`-byte inputs cannot hold a PQ signature,
/// `3_310` cannot hold Hybrid/SLH-DSA, and `5_263`/`5_359` cannot hold SLH-DSA; dynamic
/// opcode metering in `ScriptEngine` is recommended to bound `OP_DUP`-repeated checks inside
/// `ScriptHash` scripts that match fixed PQ wire lengths (`5_263`/`5_359`/`7_890`).
pub fn infer_tx_sigop_weights(tx: &Transaction) -> Vec<SigOpWeight> {
    let mut weights = Vec::with_capacity(tx.inputs.len());
    for input in &tx.inputs {
        let ss = &input.signature_script;
        let declared = usize::from(input.sig_op_count);
        let inferred_wire = match ss.len() {
            RAW_SECP256K1_SIG_SCRIPT_LEN | RAW_SECP256K1_ALT_SIG_SCRIPT_LEN => {
                Some(SigOpWeight::Classical)
            }
            RAW_MLDSA65_SIG_SCRIPT_LEN => Some(SigOpWeight::MlDsa65),
            RAW_SLHDSA128S_SIG_SCRIPT_LEN => Some(SigOpWeight::SlhDsaShake128s),
            PQ_HASH_SECP256K1_SIG_SCRIPT_LEN if ss.get(1) == Some(&SIG_ALG_SECP256K1) => {
                Some(SigOpWeight::Classical)
            }
            PQ_HASH_MLDSA65_SIG_SCRIPT_LEN if ss.get(1) == Some(&SIG_ALG_MLDSA65) => {
                Some(SigOpWeight::MlDsa65)
            }
            PQ_HASH_SLHDSA128S_SIG_SCRIPT_LEN if ss.get(1) == Some(&SIG_ALG_SLHDSA128S) => {
                Some(SigOpWeight::SlhDsaShake128s)
            }
            PQ_HASH_HYBRID_SIG_SCRIPT_LEN if ss.get(1) == Some(&SIG_ALG_HYBRID_SECP_MLDSA65) => {
                Some(SigOpWeight::HybridSecpMlDsa65)
            }
            _ => None,
        };

        if let Some(wire_weight) = inferred_wire {
            weights.push(wire_weight);
            // Charge any additional declared sigops beyond the inferred verification.
            for _ in 1..declared {
                weights.push(SigOpWeight::Classical);
            }
        } else {
            // Strip the leading `sighash_byte` to match `verify_input_script` -> `ScriptEngine::execute`.
            let script_body = ss.get(1..).unwrap_or(&[]);
            let parsed = parse_script_sigop_weights(script_body);
            let parsed_mass = parsed
                .iter()
                .fold(0_u64, |acc, w| acc.saturating_add(w.mass_units()));
            let declared_mass = u64::from(input.sig_op_count).saturating_mul(MASS_PER_SIG_OP);
            if parsed_mass >= declared_mass {
                weights.extend(parsed);
            } else {
                for _ in 0..declared {
                    weights.push(SigOpWeight::Classical);
                }
            }
        }
    }
    weights
}

/// Computes compute mass using PQ-aware [`SigOpWeight`] billing inferred from input scripts.
pub fn calc_tx_compute_mass_pq(tx: &Transaction) -> u64 {
    let sigops = infer_tx_sigop_weights(tx);
    calc_tx_mass_with_sigops(tx, &sigops)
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

    #[test]
    fn script_hash_pq_opcode_parsing_skips_push_data_and_blocks_underpricing() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let make_tx = |sig_script: Vec<u8>, sig_op_count: u8| {
            Transaction::new(
                TX_VERSION,
                vec![TransactionInput::new(
                    TransactionOutpoint::new(Hash::from_u64_word(7), 0),
                    sig_script,
                    0,
                    sig_op_count,
                )],
                vec![TransactionOutput::new(1_000, spk.clone())],
                0,
                SubnetworkId::NATIVE,
                0,
                Vec::new(),
            )
        };

        // 1. ScriptHash with executable OP_CHECK_SIG_SLHDSA (0xb2) + sig_op_count = 0 bills 16_000.
        let slh_script = vec![0x01, 0x01, 0xaa, OP_CHECK_SIG_SLHDSA]; // sighash + push 0xaa + 0xb2
        let slh_tx = make_tx(slh_script, 0);
        assert_eq!(
            infer_tx_sigop_weights(&slh_tx),
            vec![SigOpWeight::SlhDsaShake128s]
        );
        assert_eq!(
            calc_tx_compute_mass_pq(&slh_tx),
            calc_tx_compute_mass(&slh_tx) + SigOpWeight::SlhDsaShake128s.mass_units()
        );

        // 1b. SEC-002 exact exploit payload #1: sighash(0x01) + push75(0x4e, 0xffffffff, 70 zeros) + 0xb2.
        let mut exploit_1 = vec![0x01, 0x4b, OP_PUSHDATA4, 0xff, 0xff, 0xff, 0xff];
        exploit_1.resize(exploit_1.len() + 70, 0x00);
        exploit_1.push(OP_CHECK_SIG_SLHDSA);
        let exploit_1_tx = make_tx(exploit_1, 0);
        assert_eq!(
            infer_tx_sigop_weights(&exploit_1_tx),
            vec![SigOpWeight::SlhDsaShake128s]
        );
        assert!(
            calc_tx_compute_mass_pq(&exploit_1_tx) >= SigOpWeight::SlhDsaShake128s.mass_units()
        );

        // 1c. SEC-002 exact exploit payload #2: sighash(0x01) + 0xb2.
        let exploit_2_tx = make_tx(vec![0x01, OP_CHECK_SIG_SLHDSA], 0);
        assert_eq!(
            infer_tx_sigop_weights(&exploit_2_tx),
            vec![SigOpWeight::SlhDsaShake128s]
        );
        assert!(
            calc_tx_compute_mass_pq(&exploit_2_tx) >= SigOpWeight::SlhDsaShake128s.mass_units()
        );

        // 2. Push-data payload containing 0xb2 MUST NOT be billed as OP_CHECK_SIG_SLHDSA.
        let push_b2_direct = vec![0x02, OP_CHECK_SIG_SLHDSA, OP_CHECK_SIG_HYBRID, 0x75]; // push 2 bytes, OP_DROP
        assert!(parse_script_sigop_weights(&push_b2_direct).is_empty());
        let push_b2_pd1 = vec![
            OP_PUSHDATA1,
            0x03,
            OP_CHECK_SIG_SLHDSA,
            OP_CHECK_SIG_PQ,
            OP_CHECKSIG,
        ];
        assert!(parse_script_sigop_weights(&push_b2_pd1).is_empty());
        // With leading sighash byte as received by `infer_tx_sigop_weights`:
        let mut push_b2_with_sighash = vec![0x01];
        push_b2_with_sighash.extend_from_slice(&push_b2_direct);
        let push_b2_tx = make_tx(push_b2_with_sighash, 0);
        assert!(infer_tx_sigop_weights(&push_b2_tx).is_empty());

        // 3. Truncated push-data stops safely with zero panic.
        assert!(parse_script_sigop_weights(&[0x4c]).is_empty());
        assert!(parse_script_sigop_weights(&[0x4d, 0x05]).is_empty());
        assert!(parse_script_sigop_weights(&[0x4e, 0xff, 0xff, 0xff, 0xff]).is_empty());

        // 4. PubKeyHashPQ Secp256k1 (0x01, len 98) with sig_op_count = 0 bills 1_000.
        let mut pkh_secp = vec![0x01, SIG_ALG_SECP256K1];
        pkh_secp.resize(PQ_HASH_SECP256K1_SIG_SCRIPT_LEN, 0x55);
        let secp_tx = make_tx(pkh_secp, 0);
        assert_eq!(
            infer_tx_sigop_weights(&secp_tx),
            vec![SigOpWeight::Classical]
        );
        assert_eq!(
            calc_tx_compute_mass_pq(&secp_tx),
            calc_tx_compute_mass(&secp_tx) + SigOpWeight::Classical.mass_units()
        );

        // 5. Classical PubKey (len 65 and 66) with sig_op_count = 0 bills 1_000.
        assert_eq!(
            infer_tx_sigop_weights(&make_tx(vec![0x01; 65], 0)),
            vec![SigOpWeight::Classical]
        );
        assert_eq!(
            infer_tx_sigop_weights(&make_tx(vec![0x01; 66], 0)),
            vec![SigOpWeight::Classical]
        );
    }
}
