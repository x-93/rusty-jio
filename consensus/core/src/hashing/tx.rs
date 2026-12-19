//! Transaction identifier (`id`) and full witness-committing (`hash`) functions.

use jio_hashes::{Hash, HasherBase, TransactionHash, TransactionID};

use crate::tx::{Transaction, TransactionInput, TransactionOutput};

/// Computes the non-malleable [`TransactionId`](crate::tx::TransactionId) for `tx`
/// under `TransactionID` (omitting `signature_script` and `sig_op_count`).
pub fn id(tx: &Transaction) -> Hash {
    let mut hasher = TransactionID::new();
    write_tx_body(&mut hasher, tx, false);
    hasher.finalize()
}

/// Computes the full witness-committing transaction hash for `tx` under `TransactionHash`
/// (including `signature_script` and `sig_op_count`).
pub fn hash(tx: &Transaction) -> Hash {
    let mut hasher = TransactionHash::new();
    write_tx_body(&mut hasher, tx, true);
    hasher.finalize()
}

/// Alias for [`hash`].
pub fn hash_tx(tx: &Transaction) -> Hash {
    hash(tx)
}

fn write_tx_body<H: HasherBase>(hasher: &mut H, tx: &Transaction, include_witness: bool) {
    hasher
        .update(tx.version.to_le_bytes())
        .update((tx.inputs.len() as u64).to_le_bytes());
    for input in &tx.inputs {
        write_input(hasher, input, include_witness);
    }

    hasher.update((tx.outputs.len() as u64).to_le_bytes());
    for output in &tx.outputs {
        write_output(hasher, output);
    }

    hasher
        .update(tx.lock_time.to_le_bytes())
        .update(tx.subnetwork_id.as_bytes());
    if !tx.subnetwork_id.is_native() || include_witness {
        hasher
            .update(tx.gas.to_le_bytes())
            .update((tx.payload.len() as u64).to_le_bytes())
            .update(&tx.payload);
    }
}

fn write_input<H: HasherBase>(hasher: &mut H, input: &TransactionInput, include_witness: bool) {
    hasher
        .update(input.previous_outpoint.transaction_id)
        .update(input.previous_outpoint.index.to_le_bytes());
    if include_witness {
        hasher
            .update((input.signature_script.len() as u64).to_le_bytes())
            .update(&input.signature_script);
    }
    hasher.update(input.sequence.to_le_bytes());
    if include_witness {
        hasher.update([input.sig_op_count]);
    }
}

fn write_output<H: HasherBase>(hasher: &mut H, output: &TransactionOutput) {
    hasher
        .update(output.value.to_le_bytes())
        .update(output.script_public_key.version.to_le_bytes())
        .update((output.script_public_key.len() as u64).to_le_bytes())
        .update(output.script_public_key.script());
}
