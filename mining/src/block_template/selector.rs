use crate::mempool::Mempool;
use consensus_core::tx::Transaction;
use std::sync::Arc;

pub struct SelectionResult {
    pub transactions: Vec<Arc<Transaction>>,
    pub total_mass: u64,
    pub total_fees: u64,
}

pub fn select_transactions_for_block(
    mempool: &Mempool,
    max_block_mass: u64,
    reserved_coinbase_mass: u64,
) -> SelectionResult {
    let available_mass = max_block_mass.saturating_sub(reserved_coinbase_mass);
    let (transactions, total_mass, total_fees) =
        mempool.select_transactions_for_block(available_mass);

    SelectionResult {
        transactions,
        total_mass,
        total_fees,
    }
}
