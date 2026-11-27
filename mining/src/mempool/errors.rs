use consensus_core::errors::tx::TxRuleError;
use consensus_core::tx::{TransactionId, TransactionOutpoint};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum MempoolError {
    #[error("Transaction rule error: {0}")]
    TxRule(#[from] TxRuleError),

    #[error("Transaction {0} is already in the mempool")]
    AlreadyInMempool(TransactionId),

    #[error("Transaction {0} is already known as an orphan")]
    AlreadyInOrphanPool(TransactionId),

    #[error("Outpoint {0:?} is already spent by transaction in mempool")]
    DoubleSpend(TransactionOutpoint),

    #[error("Transaction underpays minimum fee: provided {0}, minimum required {1}")]
    Underpaying(u64, u64),

    #[error("Replace-by-fee underpays: replacement fee {0} <= existing fee {1}")]
    ReplacementUnderpaying(u64, u64),

    #[error("Mempool capacity exceeded: current {0}, max {1}")]
    MempoolIsFull(usize, usize),

    #[error("Transaction {0} has missing parents, placed in orphan pool")]
    OrphanTransaction(TransactionId),

    #[error("Transaction {0} has missing inputs")]
    MissingInputs(TransactionId),

    #[error("Consensus validation error: {0}")]
    ConsensusError(String),

    #[error("Non-standard transaction: {0}")]
    NonStandard(String),
}

pub type MempoolResult<T> = Result<T, MempoolError>;
