//! Difficulty calculation error types.

use std::fmt;

/// Errors produced by difficulty adjustment calculations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DifficultyError {
    /// Difficulty target overflowed or fell out of bounds.
    OutOfRange,
    /// Compact difficulty `bits` encoding is invalid or non-canonical.
    InvalidCompactBits(u32),
    /// Computed target exceeds the network's maximum allowed target.
    TargetExceedsNetworkMax,
}

impl fmt::Display for DifficultyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange => f.write_str("difficulty target fell out of valid range"),
            Self::InvalidCompactBits(bits) => {
                write!(f, "invalid compact difficulty bits: {bits:#010x}")
            }
            Self::TargetExceedsNetworkMax => {
                f.write_str("difficulty target exceeds network maximum target")
            }
        }
    }
}

impl std::error::Error for DifficultyError {}
