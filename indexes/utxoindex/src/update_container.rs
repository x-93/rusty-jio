use std::collections::BTreeMap;

use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_index_core::IndexedTxHistoryEntry;

/// Tracks incremental address transaction history deltas during UTXO diff application.
#[derive(Debug, Default)]
pub struct UtxoIndexUpdateContainer {
    pub tx_history: BTreeMap<ScriptPublicKey, Vec<IndexedTxHistoryEntry>>,
}

impl UtxoIndexUpdateContainer {
    pub fn record_tx(&mut self, spk: ScriptPublicKey, entry: IndexedTxHistoryEntry) {
        let list = self.tx_history.entry(spk).or_default();
        if !list
            .iter()
            .any(|e| e.transaction_id == entry.transaction_id)
        {
            list.push(entry);
        }
    }
}
