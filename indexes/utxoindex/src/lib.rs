//! Persistent script-indexed UTXO set, circulating supply, and address tx history index.

pub mod core;
pub mod index;
pub mod stores;
pub mod update_container;

pub use index::UtxoIndex;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use jio_consensus_core::Hash;
    use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
    use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
    use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
    use jio_database::db::MemoryStore;
    use jio_index_core::UtxoIndexApi;

    use super::*;

    #[test]
    fn utxo_index_tracks_balances_and_circulating_supply() {
        let store = Arc::new(MemoryStore::new());
        let index = UtxoIndex::new(store).expect("init index");

        let spk_a = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let spk_b = ScriptPublicKey::new(0, vec![0xbb; 34]);
        let op1 = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let op2 = TransactionOutpoint::new(Hash::from_u64_word(2), 0);

        let mut diff1 = UtxoDiff::default();
        diff1
            .add
            .insert(op1, UtxoEntry::new(50_000, spk_a.clone(), 1, true));
        diff1
            .add
            .insert(op2, UtxoEntry::new(25_000, spk_b.clone(), 1, false));
        index.apply_utxo_diff(&diff1).expect("apply diff1");

        assert_eq!(index.get_balance_by_script(&spk_a), 50_000);
        assert_eq!(index.get_balance_by_script(&spk_b), 25_000);
        assert_eq!(index.get_circulating_supply(), 75_000);
        let (cnt_a, hist_a) = index.get_tx_history_by_script(&spk_a, 10, 0);
        assert_eq!(cnt_a, 1);
        assert_eq!(hist_a[0].transaction_id, op1.transaction_id);

        let mut diff2 = UtxoDiff::default();
        diff2
            .remove
            .insert(op1, UtxoEntry::new(50_000, spk_a.clone(), 1, true));
        index.apply_utxo_diff(&diff2).expect("apply diff2");

        assert_eq!(index.get_balance_by_script(&spk_a), 0);
        assert_eq!(index.get_circulating_supply(), 25_000);
    }
}
