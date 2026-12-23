//! Difficulty calculation error types.

use std::fmt;

/// Result alias for difficulty calculation operations.
pub type DifficultyResult<T> = Result<T, DifficultyError>;

/// Errors produced by difficulty adjustment calculations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DifficultyError {
    /// Difficulty target overflowed or fell out of bounds.
    OutOfRange,
    /// Compact difficulty `bits` encoding is invalid or non-canonical.
    InvalidCompactBits(u32),
    /// Computed target exceeds the network's maximum allowed target.
    TargetExceedsNetworkMax,
    /// Window size is below the minimum required for hashrate estimation.
    UnderMinWindowSizeAllowed(usize, usize),
    /// All timestamps in the difficulty window are identical.
    EmptyTimestampRange,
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
            Self::UnderMinWindowSizeAllowed(actual, min) => {
                write!(f, "window size {actual} is below minimum allowed {min}")
            }
            Self::EmptyTimestampRange => f.write_str("difficulty window has empty timestamp range"),
        }
    }
}

impl std::error::Error for DifficultyError {}
