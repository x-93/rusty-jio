use crate::feerate::FeeRate;
use consensus_core::tx::Transaction;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct CandidateTransaction {
    pub tx: Arc<Transaction>,
    pub fee: u64,
    pub mass: u64,
    pub feerate: FeeRate,
}

impl CandidateTransaction {
    pub fn new(tx: Arc<Transaction>, fee: u64, mass: u64) -> Self {
        Self {
            feerate: FeeRate::new(fee, mass),
            tx,
            fee,
            mass,
        }
    }
}
