//! UTXO operation errors.

use std::fmt;

use crate::errors::tx::TxError;
use crate::tx::TransactionOutpoint;

/// Errors returned by UTXO view, collection, or diff operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UtxoError {
    /// Referenced output does not exist in the UTXO view.
    MissingOutpoint(TransactionOutpoint),
    /// Referenced outpoint was already spent in the current diff or transaction.
    AlreadySpent(TransactionOutpoint),
    /// Outpoint already exists in the UTXO set or diff additions.
    OutpointAlreadyExists(TransactionOutpoint),
    /// Conflicting addition and removal for the same outpoint.
    ConflictingDiff(TransactionOutpoint),
    /// Underlying transaction construction/population error.
    Tx(TxError),
}

impl fmt::Display for UtxoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingOutpoint(op) => write!(f, "missing UTXO outpoint: {op}"),
            Self::AlreadySpent(op) => write!(f, "UTXO outpoint already spent: {op}"),
            Self::OutpointAlreadyExists(op) => write!(f, "UTXO outpoint already exists: {op}"),
            Self::ConflictingDiff(op) => write!(f, "conflicting UTXO diff for outpoint: {op}"),
            Self::Tx(err) => write!(f, "transaction error: {err}"),
        }
    }
}

impl std::error::Error for UtxoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tx(err) => Some(err),
            Self::MissingOutpoint(_)
            | Self::AlreadySpent(_)
            | Self::OutpointAlreadyExists(_)
            | Self::ConflictingDiff(_) => None,
        }
    }
}

impl From<TxError> for UtxoError {
    fn from(value: TxError) -> Self {
        Self::Tx(value)
    }
}
