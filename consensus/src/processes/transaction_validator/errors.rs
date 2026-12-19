//! Transaction validator error definitions.

use std::fmt;

use jio_consensus_core::errors::tx::TxError;
use jio_txscript::TxScriptError;

/// Errors emitted while validating a transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxValidationError {
    /// Core transaction format or boundary error.
    Core(TxError),
    /// Transaction script or post-quantum signature verification failed.
    Script(TxScriptError),
    /// Transaction version is unsupported.
    UnsupportedVersion(u16),
    /// Output script public key version is unsupported.
    UnsupportedScriptVersion(u16),
    /// Transaction outputs exceed `MAX_SOMPI` or overflow `u64`.
    AmountOutOfRange,
    /// Transaction contains duplicate spent outpoints.
    DuplicateInput,
    /// Total spent input amount is less than total output amount.
    InsufficientInputAmount {
        /// Total input sompi.
        input: u64,
        /// Total output sompi.
        output: u64,
    },
    /// Attempted to spend an immature coinbase output.
    CoinbaseMaturity {
        /// Block DAA score where the coinbase output was created.
        utxo_daa_score: u64,
        /// Current block DAA score.
        block_daa_score: u64,
        /// Required maturity depth.
        maturity: u64,
    },
    /// Transaction lock-time has not been reached yet.
    LockTimeNotReached,
}

impl fmt::Display for TxValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(err) => write!(f, "transaction core error: {err}"),
            Self::Script(err) => write!(f, "transaction script error: {err}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported transaction version: {v}"),
            Self::UnsupportedScriptVersion(v) => {
                write!(f, "unsupported script public key version: {v}")
            }
            Self::AmountOutOfRange => f.write_str("transaction output amount out of range"),
            Self::DuplicateInput => f.write_str("transaction contains duplicate input outpoints"),
            Self::InsufficientInputAmount { input, output } => {
                write!(f, "input sum {input} is less than output sum {output}")
            }
            Self::CoinbaseMaturity {
                utxo_daa_score,
                block_daa_score,
                maturity,
            } => write!(
                f,
                "coinbase output from DAA {utxo_daa_score} requires maturity {maturity} (current {block_daa_score})"
            ),
            Self::LockTimeNotReached => f.write_str("transaction lock time not reached"),
        }
    }
}

impl std::error::Error for TxValidationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Core(err) => Some(err),
            Self::Script(err) => Some(err),
            _ => None,
        }
    }
}

impl From<TxError> for TxValidationError {
    fn from(value: TxError) -> Self {
        Self::Core(value)
    }
}

impl From<TxScriptError> for TxValidationError {
    fn from(value: TxScriptError) -> Self {
        Self::Script(value)
    }
}
