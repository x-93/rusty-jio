use super::transactions_pool::TransactionsPool;
use consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use consensus_core::utxo::UtxoView;

/// Overlay UTXO view combining confirmed consensus UTXO state with
/// unconfirmed transactions present in the mempool.
pub struct MempoolUtxoView<'a, V: UtxoView> {
    consensus_utxo_view: &'a V,
    transactions_pool: &'a TransactionsPool,
    current_daa_score: u64,
}

impl<'a, V: UtxoView> MempoolUtxoView<'a, V> {
    pub fn new(
        consensus_utxo_view: &'a V,
        transactions_pool: &'a TransactionsPool,
        current_daa_score: u64,
    ) -> Self {
        Self {
            consensus_utxo_view,
            transactions_pool,
            current_daa_score,
        }
    }
}

impl<'a, V: UtxoView> UtxoView for MempoolUtxoView<'a, V> {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        // 1. Check if the outpoint was created by an unconfirmed transaction in the pool
        if let Some(mempool_tx) = self.transactions_pool.get(&outpoint.transaction_id) {
            let tx = &mempool_tx.transaction;
            if let Some(output) = tx.outputs.get(outpoint.index as usize) {
                return Some(UtxoEntry::new(
                    output.value,
                    output.script_public_key.clone(),
                    self.current_daa_score,
                    false,
                ));
            }
        }

        // 2. Fall back to confirmed consensus UTXO view
        self.consensus_utxo_view.get(outpoint)
    }
}
