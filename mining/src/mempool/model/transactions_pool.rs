use super::tx::MempoolTransaction;
use crate::feerate::FeeRate;
use consensus_core::tx::{TransactionId, TransactionOutpoint};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Default)]
pub struct TransactionsPool {
    by_id: HashMap<TransactionId, MempoolTransaction>,
    by_outpoint: HashMap<TransactionOutpoint, TransactionId>,
    feerate_index: BTreeSet<(FeeRate, TransactionId)>,
    total_mass: u64,
}

impl TransactionsPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn total_mass(&self) -> u64 {
        self.total_mass
    }

    pub fn contains(&self, id: &TransactionId) -> bool {
        self.by_id.contains_key(id)
    }

    pub fn get(&self, id: &TransactionId) -> Option<&MempoolTransaction> {
        self.by_id.get(id)
    }

    pub fn get_by_outpoint(&self, outpoint: &TransactionOutpoint) -> Option<&MempoolTransaction> {
        let tx_id = self.by_outpoint.get(outpoint)?;
        self.by_id.get(tx_id)
    }

    pub fn insert(&mut self, mempool_tx: MempoolTransaction) {
        let id = mempool_tx.id();
        let feerate = mempool_tx.feerate;
        self.total_mass += mempool_tx.mass;

        for input in &mempool_tx.transaction.inputs {
            self.by_outpoint.insert(input.previous_outpoint, id);
        }

        self.feerate_index.insert((feerate, id));
        self.by_id.insert(id, mempool_tx);
    }

    pub fn remove(&mut self, id: &TransactionId) -> Option<MempoolTransaction> {
        let mempool_tx = self.by_id.remove(id)?;
        self.total_mass = self.total_mass.saturating_sub(mempool_tx.mass);
        self.feerate_index.remove(&(mempool_tx.feerate, *id));

        for input in &mempool_tx.transaction.inputs {
            self.by_outpoint.remove(&input.previous_outpoint);
        }

        Some(mempool_tx)
    }

    /// Iterates over all transactions ordered by fee-rate descending (highest first).
    pub fn iter_by_feerate_desc(&self) -> impl Iterator<Item = &MempoolTransaction> {
        self.feerate_index
            .iter()
            .rev()
            .filter_map(|(_, id)| self.by_id.get(id))
    }

    /// All transactions in the pool.
    pub fn all_transactions(&self) -> impl Iterator<Item = &MempoolTransaction> {
        self.by_id.values()
    }
}
