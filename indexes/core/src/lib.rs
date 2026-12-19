//! Core UTXO index entry models and query trait.

use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};

/// Outpoint paired with its unspent [`UtxoEntry`] for address/script queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedUtxoEntry {
    /// Outpoint identifier.
    pub outpoint: TransactionOutpoint,
    /// Unspent entry details.
    pub entry: UtxoEntry,
}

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
}
