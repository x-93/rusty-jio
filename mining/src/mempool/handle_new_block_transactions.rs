use super::context::MempoolValidationContext;
use super::model::orphan_pool::OrphanPool;
use super::model::transactions_pool::TransactionsPool;
use super::remove_transaction::remove_transaction_and_descendants;
use super::validate_and_insert_transaction::{InsertionResult, validate_and_insert_transaction};
use consensus_core::block::Block;
use consensus_core::tx::TransactionId;
use consensus_core::utxo::UtxoView;

pub fn handle_new_block_transactions<V: UtxoView>(
    block: &Block,
    pool: &mut TransactionsPool,
    orphan_pool: &mut OrphanPool,
    ctx: &MempoolValidationContext<V>,
) -> Vec<TransactionId> {
    let mut promoted_tx_ids = Vec::new();
    let mut orphans_to_recheck = Vec::new();

    // 1. Remove confirmed block transactions and any conflicting transactions
    for tx in block.transactions.iter() {
        let tx_id = tx.id();
        pool.remove(&tx_id);
        orphan_pool.remove(&tx_id);

        // Remove conflicting double-spending transactions from pool
        for input in &tx.inputs {
            if let Some(conflicting) = pool.get_by_outpoint(&input.previous_outpoint) {
                let conflict_id = conflicting.id();
                remove_transaction_and_descendants(&conflict_id, pool);
            }
        }

        // Pull orphans that were waiting on this transaction
        let mut unblocked = orphan_pool.get_children_of(&tx_id);
        orphans_to_recheck.append(&mut unblocked);
    }

    // 2. Attempt to validate and insert unblocked orphans
    while let Some(orphan_tx) = orphans_to_recheck.pop() {
        if let Ok(InsertionResult::Accepted(id)) =
            validate_and_insert_transaction(orphan_tx, pool, orphan_pool, ctx)
        {
            promoted_tx_ids.push(id);
            // If this child was accepted, see if more orphans are now unblocked!
            let mut newly_unblocked = orphan_pool.get_children_of(&id);
            orphans_to_recheck.append(&mut newly_unblocked);
        }
    }

    promoted_tx_ids
}
