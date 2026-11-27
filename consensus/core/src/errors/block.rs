use std::fmt::{self, Display, Formatter};
use crate::BlueWorkType;
use crate::errors::coinbase::CoinbaseError;
use crate::errors::tx::TxRuleError;
use crate::tx::{TransactionId, TransactionOutpoint};
use jio_hashes::Hash;
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwoDimVecDisplay<T>(pub T);

impl<T: AsRef<[Vec<Hash>]>> Display for TwoDimVecDisplay<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0.as_ref())
    }
}

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum RuleError {
    #[error("Block {0} already exists in the DAG")]
    BlockAlreadyExists(Hash),

    #[error("Block is marked as known invalid")]
    KnownInvalid,

    #[error("Block proof of work is invalid (does not meet target)")]
    InvalidPoW,

    #[error("Block timestamp {0} is too old (less than past median time {1})")]
    TimeTooOld(u64, u64),

    #[error("Block timestamp {0} is too far into the future (max allowed {1})")]
    TimeTooFarIntoTheFuture(u64, u64),

    #[error("Block has no parents")]
    NoParents,

    #[error("Block has too many parents ({0} > max {1})")]
    TooManyParents(usize, usize),

    #[error("Block has genesis/origin as non-first parent")]
    OriginParent,

    #[error("Block parent {0} is invalid")]
    InvalidParent(Hash),

    #[error("Block missing parents: {0:?}")]
    MissingParents(Vec<Hash>),

    #[error("Block parents {0} and {1} have invalid reachability relation")]
    InvalidParentsRelation(Hash, Hash),

    #[error("Block violates pruning point {0}")]
    PruningViolation(Hash),

    #[error("Unexpected header DAA score: expected {0}, got {1}")]
    UnexpectedHeaderDaaScore(u64, u64),

    #[error("Unexpected difficulty bits: got {0}, expected {1}")]
    UnexpectedDifficulty(u32, u32),

    #[error("Mergeset size {0} exceeds limit {1}")]
    MergeSetTooBig(u64, u64),

    #[error("Unexpected header blue score: expected {0}, got {1}")]
    UnexpectedHeaderBlueScore(u64, u64),

    #[error("Unexpected header blue work: expected {0:?}, got {1:?}")]
    UnexpectedHeaderBlueWork(BlueWorkType, BlueWorkType),

    #[error("Unexpected indirect parents: expected {0}, got {1}")]
    UnexpectedIndirectParents(TwoDimVecDisplay<Vec<Vec<Hash>>>, TwoDimVecDisplay<Vec<Vec<Hash>>>),

    #[error("Wrong header pruning point: expected {0}, got {1}")]
    WrongHeaderPruningPoint(Hash, Hash),

    #[error("Block violates bounded merge depth")]
    ViolatingBoundedMergeDepth,

    #[error("Wrong block version {0}")]
    WrongBlockVersion(u16),

    #[error("Block has no transactions")]
    NoTransactions,

    #[error("Merkle root mismatch: header {0}, calculated {1}")]
    BadMerkleRoot(Hash, Hash),

    #[error("First transaction is not coinbase")]
    FirstTxNotCoinbase,

    #[error("Multiple coinbase transactions at index {0}")]
    MultipleCoinbases(usize),

    #[error("Transaction {0} failed isolation validation: {1}")]
    TxInIsolationValidationFailed(TransactionId, TxRuleError),

    #[error("Block mass exceeds mass limit {0}")]
    ExceedsMassLimit(u64),

    #[error("Double spend in same block at outpoint {0:?}")]
    DoubleSpendInSameBlock(TransactionOutpoint),

    #[error("Chained transaction spending intra-block outpoint {0:?}")]
    ChainedTransaction(TransactionOutpoint),

    #[error("Duplicate transaction {0} in block")]
    DuplicateTransactions(TransactionId),

    #[error("Transaction {0} failed in-context validation: {1}")]
    TxInContextFailed(TransactionId, TxRuleError),

    #[error("Bad coinbase payload blue score: payload {0}, header {1}")]
    BadCoinbasePayloadBlueScore(u64, u64),

    #[error("Wrong block subsidy: expected {0}, got {1}")]
    WrongSubsidy(u64, u64),

    #[error("Bad coinbase payload: {0}")]
    BadCoinbasePayload(CoinbaseError),

    #[error("Accepted ID Merkle root mismatch for block {0}: in header {1}, calculated {2}")]
    BadAcceptedIDMerkleRoot(Hash, Hash, Hash),

    #[error("Bad coinbase transaction in virtual context")]
    BadCoinbaseTransaction,

    #[error("UTXO commitment mismatch for block {0}: in header {1}, calculated {2}")]
    BadUTXOCommitment(Hash, Hash, Hash),

    #[error("Invalid transactions in UTXO context: {0} of {1} transactions are invalid")]
    InvalidTransactionsInUtxoContext(usize, usize),

    #[error("Invalid transactions in new block template: {0:?}")]
    InvalidTransactionsInNewBlock(Vec<(TransactionId, TxRuleError)>),

    #[error("Insufficient DAA window size: {0}")]
    InsufficientDaaWindowSize(usize),
}

pub type BlockProcessResult<T> = Result<T, RuleError>;
