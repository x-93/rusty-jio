//! Core UTXO index entry models and query trait.

pub mod indexed_utxos;

pub use indexed_utxos::{IndexedTxHistoryEntry, IndexedUtxoEntry};
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;

/// Read-only query API implemented by UTXO indexers.
pub trait UtxoIndexApi {
    /// Returns all unspent entries locked by `script_public_key`.
    fn get_utxos_by_script(&self, script_public_key: &ScriptPublicKey) -> Vec<IndexedUtxoEntry>;

    /// Returns total unspent sompi balance locked by `script_public_key`.
    fn get_balance_by_script(&self, script_public_key: &ScriptPublicKey) -> u64 {
        self.get_utxos_by_script(script_public_key)
            .iter()
            .fold(0_u64, |acc, item| acc.saturating_add(item.entry.amount))
    }

    /// Returns total circulating sompi supply tracked by the index.
    fn get_circulating_supply(&self) -> u64;

    /// Returns `(total_count, page_entries)` of indexed transactions touching `script_public_key`.
    fn get_tx_history_by_script(
        &self,
        _script_public_key: &ScriptPublicKey,
        _limit: usize,
        _offset: usize,
    ) -> (u64, Vec<IndexedTxHistoryEntry>) {
        (0, Vec::new())
    }
}
