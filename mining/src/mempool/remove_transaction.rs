use super::model::transactions_pool::TransactionsPool;
use consensus_core::tx::TransactionId;
use std::collections::HashSet;

pub fn remove_transaction_and_descendants(
    tx_id: &TransactionId,
    pool: &mut TransactionsPool,
) -> Vec<TransactionId> {
    let mut removed = Vec::new();
    let mut to_remove = vec![*tx_id];
    let mut visited = HashSet::new();

    while let Some(current_id) = to_remove.pop() {
        if !visited.insert(current_id) {
            continue;
        }

        if let Some(_mempool_tx) = pool.remove(&current_id) {
            removed.push(current_id);

            // Find all pool transactions spending outputs of current_id
            for other_tx in pool.all_transactions() {
                for input in &other_tx.transaction.inputs {
                    if input.previous_outpoint.transaction_id == current_id {
                        to_remove.push(other_tx.id());
                    }
                }
            }
        }
    }

    removed
}
