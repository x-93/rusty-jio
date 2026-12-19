//! Block validation error types.

use std::fmt;

use jio_hashes::Hash;

/// Errors produced during block structural and body validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockError {
    /// Block contains duplicate transactions.
    DuplicateTransaction(Hash),
    /// Block `hash_merkle_root` does not match its transactions.
    InvalidMerkleRoot,
    /// Block body contains zero transactions (missing coinbase).
    EmptyTransactions,
    /// Block references duplicate direct parent hashes.
    DuplicateParent(Hash),
    /// Block exceeds maximum allowed direct parents.
    TooManyParents {
        /// Actual direct parent count.
        actual: usize,
        /// Maximum allowed parent count.
        max: usize,
    },
    /// Block exceeds maximum allowed total mass.
    ExcessiveBlockMass {
        /// Actual computed block mass.
        actual: u64,
        /// Configured maximum block mass.
        max: u64,
    },
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTransaction(id) => write!(f, "duplicate transaction in block: {id}"),
            Self::InvalidMerkleRoot => {
                f.write_str("block hash_merkle_root does not match transaction list")
            }
            Self::EmptyTransactions => {
                f.write_str("block body must include a coinbase transaction")
            }
            Self::DuplicateParent(hash) => write!(f, "duplicate parent block hash: {hash}"),
            Self::TooManyParents { actual, max } => {
                write!(f, "block has {actual} parents, exceeding maximum {max}")
            }
            Self::ExcessiveBlockMass { actual, max } => {
                write!(f, "block mass {actual} exceeds maximum {max}")
            }
        }
    }
}

impl std::error::Error for BlockError {}
