//! Pruning validation error types.

use std::fmt;

use jio_hashes::Hash;

/// Errors produced during pruning point and pruning proof verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PruningError {
    /// Pruning point is invalid or fails finality invariants.
    InvalidPruningPoint,
    /// Pruning superblock proof is malformed or fails PoW linkage.
    InvalidPruningProof,
    /// Expected pruning point block is missing from local storage.
    MissingPruningPoint(Hash),
}

impl fmt::Display for PruningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPruningPoint => f.write_str("invalid pruning point"),
            Self::InvalidPruningProof => f.write_str("invalid pruning superblock proof"),
            Self::MissingPruningPoint(hash) => write!(f, "missing pruning point block: {hash}"),
        }
    }
}

impl std::error::Error for PruningError {}
