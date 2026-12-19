//! Consensus configuration error types.

use std::fmt;

/// Errors produced when validating consensus parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// Invalid target block time (must be non-zero).
    InvalidTargetBlockTime,
    /// Invalid GHOSTDAG K parameter (must be > 0).
    InvalidGhostdagK,
    /// Invalid difficulty adjustment window size.
    InvalidDifficultyWindow,
    /// Pruning depth must strictly exceed finality depth.
    InvalidPruningDepth {
        /// Configured pruning depth.
        pruning_depth: u64,
        /// Configured finality depth.
        finality_depth: u64,
    },
    /// Network identifier string is empty.
    EmptyNetworkId,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTargetBlockTime => f.write_str("target block time must be non-zero"),
            Self::InvalidGhostdagK => f.write_str("ghostdag K parameter must be non-zero"),
            Self::InvalidDifficultyWindow => {
                f.write_str("difficulty adjustment window size must be non-zero")
            }
            Self::InvalidPruningDepth {
                pruning_depth,
                finality_depth,
            } => write!(
                f,
                "pruning depth {pruning_depth} must exceed finality depth {finality_depth}"
            ),
            Self::EmptyNetworkId => f.write_str("network id must not be empty"),
        }
    }
}

impl std::error::Error for ConfigError {}
