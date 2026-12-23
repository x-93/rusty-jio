use jio_consensus_core::hashing::sighash::{SigHashReusedValues, calc_signature_hash};
use jio_consensus_core::hashing::sighash_type::SigHashType;
use jio_consensus_core::tx::{PopulatedTransaction, UtxoEntry as CoreUtxoEntry};
use jio_hashes::Hash;

use crate::error::ClientError;
use crate::result::ClientResult;
use crate::transaction::Transaction;
use crate::utxo::UtxoEntry;

/// Computes the canonical signature hash for `input_index` of a client [`Transaction`].
pub fn calc_client_sighash(
    tx: &Transaction,
    entries: &[UtxoEntry],
    input_index: usize,
    sighash_type: SigHashType,
) -> ClientResult<Hash> {
    let core_tx = tx.to_core();
    let core_entries: Vec<CoreUtxoEntry> = entries.iter().cloned().map(Into::into).collect();
    let populated = PopulatedTransaction::try_new(&core_tx, core_entries)
        .map_err(|e| ClientError::Signing(e.to_string()))?;
    let mut reused = SigHashReusedValues::new();
    calc_signature_hash(&populated, input_index, sighash_type, &mut reused)
        .map_err(|e| ClientError::Signing(e.to_string()))
}
