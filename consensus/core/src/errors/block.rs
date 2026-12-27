//! Block validation error types.

use std::fmt;

use crate::BlueWorkType;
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
    /// Block mergeset exceeds the configured `mergeset_size_limit`.
    MergesetSizeLimitExceeded {
        /// Actual mergeset size.
        actual: u64,
        /// Configured maximum mergeset size.
        max: u64,
    },
    /// Block header `bits` does not match the parent-derived DAA target.
    InvalidDifficultyBits {
        /// Difficulty bits carried by the header.
        got: u32,
        /// Expected difficulty bits derived from the parent DAA window.
        expected: u32,
    },
    /// Block header `daa_score` does not match the parent-derived expected DAA score.
    InvalidDaaScore {
        /// DAA score carried by the header.
        got: u64,
        /// Expected DAA score derived from selected parent and mergeset.
        expected: u64,
    },
    /// Block references a parent marked [`crate::blockstatus::BlockStatus::StatusInvalid`].
    InvalidParent(Hash),
    /// Block header `blue_score` does not match GHOSTDAG computation.
    InvalidBlueScore {
        /// Blue score carried by the header.
        got: u64,
        /// Expected blue score computed by GHOSTDAG.
        expected: u64,
    },
    /// Block header `blue_work` does not match GHOSTDAG computation.
    InvalidBlueWork {
        /// Blue work carried by the header.
        got: BlueWorkType,
        /// Expected blue work computed by GHOSTDAG.
        expected: BlueWorkType,
    },
    /// Block header `parents_by_level` contains empty or duplicate superblock levels.
    InvalidParentsByLevel,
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
            Self::MergesetSizeLimitExceeded { actual, max } => {
                write!(f, "block mergeset size {actual} exceeds limit {max}")
            }
            Self::InvalidDifficultyBits { got, expected } => {
                write!(
                    f,
                    "invalid difficulty bits: got {got:#x}, expected {expected:#x}"
                )
            }
            Self::InvalidDaaScore { got, expected } => {
                write!(f, "invalid DAA score: got {got}, expected {expected}")
            }
            Self::InvalidParent(hash) => {
                write!(f, "block references invalid parent: {hash}")
            }
            Self::InvalidBlueScore { got, expected } => {
                write!(f, "invalid blue score: got {got}, expected {expected}")
            }
            Self::InvalidBlueWork { got, expected } => {
                write!(f, "invalid blue work: got {got}, expected {expected}")
            }
            Self::InvalidParentsByLevel => {
                f.write_str("header parents_by_level has invalid structure")
            }
        }
    }
}

impl std::error::Error for BlockError {}
