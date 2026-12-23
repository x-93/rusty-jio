//! UTXO set override utilities for IBD pruning-point state loading.

use jio_consensus_core::quhash::{QuHash, UtxoQuHashExtensions};
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_database::db::KeyValueStore;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;

/// Replaces the persisted virtual UTXO set and pruning-point UTXO set with `entries`,
/// returning the recomputed [`QuHash`] commitment.
pub fn override_utxo_set<S: KeyValueStore>(
    storage: &ConsensusStorage<S>,
    entries: &[(TransactionOutpoint, UtxoEntry)],
) -> Result<QuHash, ConsensusError> {
    for (outpoint, _) in storage.utxo_set.entries()? {
        storage.utxo_set.delete(&outpoint)?;
    }
    storage.pruning_utxoset.clear()?;

    let mut quhash = QuHash::new();
    for (outpoint, entry) in entries {
        storage.utxo_set.put(outpoint, entry)?;
        storage.pruning_utxoset.put(outpoint, entry)?;
        quhash.add_utxo(outpoint, entry)?;
    }
    Ok(quhash)
}
