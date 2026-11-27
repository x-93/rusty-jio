use crate::feerate::FeeRate;
use consensus_core::tx::{Transaction, TransactionId};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct MempoolTransaction {
    pub transaction: Arc<Transaction>,
    pub fee: u64,
    pub mass: u64,
    pub feerate: FeeRate,
    pub added_at_daa_score: u64,
    pub added_at_timestamp: u64,
}

impl MempoolTransaction {
    pub fn new(
        transaction: Arc<Transaction>,
        fee: u64,
        mass: u64,
        added_at_daa_score: u64,
        added_at_timestamp: u64,
    ) -> Self {
        let feerate = FeeRate::new(fee, mass);
        Self {
            transaction,
            fee,
            mass,
            feerate,
            added_at_daa_score,
            added_at_timestamp,
        }
    }

    pub fn id(&self) -> TransactionId {
        self.transaction.id()
    }
}
