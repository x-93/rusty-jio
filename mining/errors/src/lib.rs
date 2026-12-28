//! Mempool and block template error definitions.

use std::fmt;

use jio_consensus_core::errors::coinbase::CoinbaseError;
use jio_consensus_core::errors::tx::TxError;
use jio_consensus_core::tx::{TransactionId, TransactionOutpoint};

/// Errors raised by mempool validation and insertion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MempoolError {
    /// Transaction already exists in the mempool.
    DuplicateTransaction(TransactionId),
    /// Transaction is a coinbase transaction (not permitted in mempool).
    CoinbaseNotAllowed,
    /// Transaction mass exceeds maximum block mass.
    ExceedsMaxMass {
        /// Transaction mass.
        mass: u64,
        /// Maximum allowed mass.
        max: u64,
    },
    /// Fee rate is below the minimum relay threshold.
    InsufficientFeeRate,
    /// Transaction conflicts with an already-queued mempool transaction spending the same outpoint.
    DoubleSpend(TransactionOutpoint),
    /// Mempool capacity limit reached.
    MempoolFull,
    /// Underlying core transaction error.
    Tx(TxError),
}

impl fmt::Display for MempoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTransaction(id) => write!(f, "duplicate mempool transaction: {id}"),
            Self::CoinbaseNotAllowed => f.write_str("coinbase transactions cannot enter mempool"),
            Self::ExceedsMaxMass { mass, max } => {
                write!(f, "transaction mass {mass} exceeds maximum {max}")
            }
            Self::InsufficientFeeRate => f.write_str("transaction fee rate below relay minimum"),
            Self::DoubleSpend(op) => {
                write!(
                    f,
                    "mempool double-spend on outpoint {}:{}",
                    op.transaction_id, op.index
                )
            }
            Self::MempoolFull => f.write_str("mempool capacity limit reached"),
            Self::Tx(err) => write!(f, "transaction error: {err}"),
        }
    }
}

impl std::error::Error for MempoolError {}

impl From<TxError> for MempoolError {
    fn from(value: TxError) -> Self {
        Self::Tx(value)
    }
}

/// Errors raised while assembling a block template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockTemplateError {
    /// No parent hashes were supplied for the template.
    MissingParents,
    /// Coinbase payload serialization failed.
    Coinbase(CoinbaseError),
}

impl fmt::Display for BlockTemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingParents => f.write_str("block template requires at least one parent"),
            Self::Coinbase(err) => write!(f, "coinbase template error: {err}"),
        }
    }
}

impl std::error::Error for BlockTemplateError {}

impl From<CoinbaseError> for BlockTemplateError {
    fn from(value: CoinbaseError) -> Self {
        Self::Coinbase(value)
    }
}
