//! Transaction signature hash computation with $O(N)$ reused sub-digests.

use jio_hashes::{Hash, HasherBase, TransactionSigningHash, ZERO_HASH};

use crate::errors::tx::TxError;
use crate::hashing::sighash_type::SigHashType;
use crate::tx::{Transaction, TransactionOutput, VerifiableTransaction};

/// Cached intermediate digests reused across inputs of the same transaction so
/// signing or verifying $N$ inputs runs in $O(N)$ instead of $O(N^2)$ hashing work.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SigHashReusedValues {
    previous_outputs_hash: Option<Hash>,
    sequences_hash: Option<Hash>,
    sig_op_counts_hash: Option<Hash>,
    outputs_hash: Option<Hash>,
    payload_hash: Option<Hash>,
}

impl SigHashReusedValues {
    /// Creates an empty [`SigHashReusedValues`] cache.
    pub const fn new() -> Self {
        Self {
            previous_outputs_hash: None,
            sequences_hash: None,
            sig_op_counts_hash: None,
            outputs_hash: None,
            payload_hash: None,
        }
    }
}

/// Computes the domain-separated signature hash for `input_index` of `verifiable_tx`.
pub fn calc_signature_hash(
    verifiable_tx: &impl VerifiableTransaction,
    input_index: usize,
    hash_type: SigHashType,
    reused: &mut SigHashReusedValues,
) -> Result<Hash, TxError> {
    let tx = verifiable_tx.tx();
    let Some((input, utxo_entry)) = verifiable_tx.populated_input(input_index) else {
        return Err(TxError::InputIndexOutOfBounds {
            index: input_index,
            len: tx.inputs.len(),
        });
    };

    let prev_outputs = get_previous_outputs_hash(tx, hash_type, reused);
    let sequences = get_sequences_hash(tx, hash_type, reused);
    let sig_ops = get_sig_op_counts_hash(tx, hash_type, reused);
    let outputs = get_outputs_hash(tx, input_index, hash_type, reused);
    let payload = get_payload_hash(tx, reused);

    let mut hasher = TransactionSigningHash::new();
    hasher
        .update(tx.version.to_le_bytes())
        .update(prev_outputs)
        .update(sequences)
        .update(sig_ops)
        .update(input.previous_outpoint.transaction_id)
        .update(input.previous_outpoint.index.to_le_bytes())
        .update(utxo_entry.script_public_key.version.to_le_bytes())
        .update((utxo_entry.script_public_key.len() as u64).to_le_bytes())
        .update(utxo_entry.script_public_key.script())
        .update(utxo_entry.amount.to_le_bytes())
        .update(input.sequence.to_le_bytes())
        .update([input.sig_op_count])
        .update(outputs)
        .update(tx.lock_time.to_le_bytes())
        .update(tx.subnetwork_id.as_bytes())
        .update(tx.gas.to_le_bytes())
        .update(payload)
        .update([hash_type.to_u8()]);
    Ok(hasher.finalize())
}

/// Legacy single-tx wrapper retained for simple callers; hashes `tx.version`, `tx.payload`,
/// and `sighash_type`. Prefer [`calc_signature_hash`] for UTXO-populated transaction signing.
pub fn calc_sighash(tx: &Transaction, sighash_type: SigHashType) -> Hash {
    let mut hasher = TransactionSigningHash::new();
    hasher
        .update(tx.version.to_le_bytes())
        .update((tx.payload.len() as u64).to_le_bytes())
        .update(&tx.payload)
        .update([sighash_type.to_u8()]);
    hasher.finalize()
}

fn get_previous_outputs_hash(
    tx: &Transaction,
    hash_type: SigHashType,
    reused: &mut SigHashReusedValues,
) -> Hash {
    if hash_type.is_sighash_anyone_can_pay() {
        return ZERO_HASH;
    }
    if let Some(cached) = reused.previous_outputs_hash {
        return cached;
    }
    let mut hasher = TransactionSigningHash::new();
    hasher.update((tx.inputs.len() as u64).to_le_bytes());
    for input in &tx.inputs {
        hasher
            .update(input.previous_outpoint.transaction_id)
            .update(input.previous_outpoint.index.to_le_bytes());
    }
    let digest = hasher.finalize();
    reused.previous_outputs_hash = Some(digest);
    digest
}

fn get_sequences_hash(
    tx: &Transaction,
    hash_type: SigHashType,
    reused: &mut SigHashReusedValues,
) -> Hash {
    if hash_type.is_sighash_anyone_can_pay()
        || hash_type.is_sighash_single()
        || hash_type.is_sighash_none()
    {
        return ZERO_HASH;
    }
    if let Some(cached) = reused.sequences_hash {
        return cached;
    }
    let mut hasher = TransactionSigningHash::new();
    hasher.update((tx.inputs.len() as u64).to_le_bytes());
    for input in &tx.inputs {
        hasher.update(input.sequence.to_le_bytes());
    }
    let digest = hasher.finalize();
    reused.sequences_hash = Some(digest);
    digest
}

fn get_sig_op_counts_hash(
    tx: &Transaction,
    hash_type: SigHashType,
    reused: &mut SigHashReusedValues,
) -> Hash {
    if hash_type.is_sighash_anyone_can_pay() {
        return ZERO_HASH;
    }
    if let Some(cached) = reused.sig_op_counts_hash {
        return cached;
    }
    let mut hasher = TransactionSigningHash::new();
    hasher.update((tx.inputs.len() as u64).to_le_bytes());
    for input in &tx.inputs {
        hasher.update([input.sig_op_count]);
    }
    let digest = hasher.finalize();
    reused.sig_op_counts_hash = Some(digest);
    digest
}

fn get_outputs_hash(
    tx: &Transaction,
    input_index: usize,
    hash_type: SigHashType,
    reused: &mut SigHashReusedValues,
) -> Hash {
    if hash_type.is_sighash_none() {
        return ZERO_HASH;
    }
    if hash_type.is_sighash_single() {
        let Some(output) = tx.outputs.get(input_index) else {
            return ZERO_HASH;
        };
        let mut hasher = TransactionSigningHash::new();
        hasher.update(1_u64.to_le_bytes());
        write_output(&mut hasher, output);
        return hasher.finalize();
    }
    if let Some(cached) = reused.outputs_hash {
        return cached;
    }
    let mut hasher = TransactionSigningHash::new();
    hasher.update((tx.outputs.len() as u64).to_le_bytes());
    for output in &tx.outputs {
        write_output(&mut hasher, output);
    }
    let digest = hasher.finalize();
    reused.outputs_hash = Some(digest);
    digest
}

fn get_payload_hash(tx: &Transaction, reused: &mut SigHashReusedValues) -> Hash {
    if tx.subnetwork_id.is_native() && tx.payload.is_empty() {
        return ZERO_HASH;
    }
    if let Some(cached) = reused.payload_hash {
        return cached;
    }
    let mut hasher = TransactionSigningHash::new();
    hasher
        .update((tx.payload.len() as u64).to_le_bytes())
        .update(&tx.payload);
    let digest = hasher.finalize();
    reused.payload_hash = Some(digest);
    digest
}

fn write_output(hasher: &mut TransactionSigningHash, output: &TransactionOutput) {
    hasher
        .update(output.value.to_le_bytes())
        .update(output.script_public_key.version.to_le_bytes())
        .update((output.script_public_key.len() as u64).to_le_bytes())
        .update(output.script_public_key.script());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::TX_VERSION;
    use crate::subnets::SubnetworkId;
    use crate::tx::script_public_key::ScriptPublicKey;
    use crate::tx::{PopulatedTransaction, TransactionInput, TransactionOutpoint, UtxoEntry};

    #[test]
    fn signature_hash_commits_to_amount_and_sighash_flags() {
        let outpoint0 = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let outpoint1 = TransactionOutpoint::new(Hash::from_u64_word(2), 1);
        let tx = Transaction::new(
            TX_VERSION,
            vec![
                TransactionInput::new(outpoint0, Vec::new(), 10, 1),
                TransactionInput::new(outpoint1, Vec::new(), 20, 1),
            ],
            vec![TransactionOutput::new(
                90_000,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let entries = vec![
            UtxoEntry::new(50_000, ScriptPublicKey::new(0, vec![0xaa; 34]), 1, false),
            UtxoEntry::new(50_000, ScriptPublicKey::new(0, vec![0xaa; 34]), 1, false),
        ];
        let pop = PopulatedTransaction::try_new(&tx, entries.clone()).expect("populated");
        let mut reused = SigHashReusedValues::new();
        let h0 = calc_signature_hash(&pop, 0, SigHashType::All, &mut reused).expect("sighash 0");
        let h1 = calc_signature_hash(&pop, 1, SigHashType::All, &mut reused).expect("sighash 1");
        assert_ne!(h0, h1);

        let mut modified_entries = entries;
        modified_entries[0].amount = 50_001;
        let pop_modified = PopulatedTransaction::try_new(&tx, modified_entries).expect("populated");
        let h0_modified = calc_signature_hash(
            &pop_modified,
            0,
            SigHashType::All,
            &mut SigHashReusedValues::new(),
        )
        .expect("modified");
        assert_ne!(h0, h0_modified);

        assert!(matches!(
            calc_signature_hash(&pop, 2, SigHashType::All, &mut SigHashReusedValues::new()),
            Err(TxError::InputIndexOutOfBounds { index: 2, len: 2 })
        ));
    }
}
