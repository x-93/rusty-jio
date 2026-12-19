//! Transaction validation error types.

use std::fmt;

/// Errors produced when validating, populating, or hashing a transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxError {
    /// Transaction has zero inputs.
    NoInputs,
    /// Input count does not match resolved UTXO entry count.
    MismatchedInputEntries,
    /// Input index exceeded `tx.inputs.len()`.
    InputIndexOutOfBounds {
        /// Requested input index.
        index: usize,
        /// Number of inputs in the transaction.
        len: usize,
    },
    /// Output or input value is zero where positive value is required (e.g. storage mass).
    ZeroValue,
}

impl fmt::Display for TxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoInputs => f.write_str("transaction must contain at least one input"),
            Self::MismatchedInputEntries => {
                f.write_str("transaction input count does not match UTXO entry count")
            }
            Self::InputIndexOutOfBounds { index, len } => {
                write!(f, "input index {index} out of bounds for {len} inputs")
            }
            Self::ZeroValue => f.write_str("transaction value must be non-zero"),
        }
    }
}

impl std::error::Error for TxError {}
