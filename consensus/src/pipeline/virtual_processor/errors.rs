//! Virtual processor error types.

use std::fmt;

use jio_consensus_core::utxo::utxo_error::UtxoError;
use jio_database::errors::DbError;

/// Errors emitted while resolving virtual state and mergeset UTXOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VirtualProcessorError {
    /// Failed to resolve virtual parents.
    InvalidVirtualParents,
    /// Underlying UTXO diff composition failed.
    Utxo(UtxoError),
    /// Underlying database read/write failed.
    Database(DbError),
}

impl fmt::Display for VirtualProcessorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVirtualParents => f.write_str("invalid virtual parents"),
            Self::Utxo(err) => write!(f, "virtual UTXO error: {err}"),
            Self::Database(err) => write!(f, "virtual database error: {err}"),
        }
    }
}

impl std::error::Error for VirtualProcessorError {}

impl From<UtxoError> for VirtualProcessorError {
    fn from(value: UtxoError) -> Self {
        Self::Utxo(value)
    }
}

impl From<DbError> for VirtualProcessorError {
    fn from(value: DbError) -> Self {
        Self::Database(value)
    }
}
