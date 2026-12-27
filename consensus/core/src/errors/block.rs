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
    /// Block mergeset size exceeds `params.mergeset_size_limit`.
    MergesetTooLarge {
        /// Actual or lower-bound mergeset size observed.
        actual: usize,
        /// Configured maximum mergeset size.
        max: u64,
    },
    /// Block merges a block deeper than `params.merge_depth`.
    MergeDepthViolation(Hash),
    /// Block merges a block violating `params.finality_depth`.
    FinalityViolation(Hash),
    /// Header `bits` does not match the expected difficulty target.
    InvalidBits {
        /// Compact bits declared by the header.
        got: u32,
        /// Expected compact bits derived from the DAA window.
        expected: u32,
    },
    /// Header `daa_score` does not match the expected GHOSTDAG DAA score.
    InvalidDaaScore {
        /// DAA score declared by the header.
        got: u64,
        /// Expected DAA score.
        expected: u64,
    },
    /// Header `utxo_commitment` does not match the selected parent's QuHash commitment.
    InvalidUtxoCommitment {
        /// Commitment declared by the header.
        got: Hash,
        /// Expected commitment.
        expected: Hash,
    },
    /// Header `accepted_id_merkle_root` does not match resolved acceptance data.
    InvalidAcceptedIdMerkleRoot {
        /// Merkle root declared by the header.
        got: Hash,
        /// Expected accepted ID merkle root.
        expected: Hash,
    },
    /// Header `pruning_point` does not match the expected pruning point.
    InvalidPruningPoint {
        /// Pruning point declared by the header.
        got: Hash,
        /// Expected pruning point.
        expected: Hash,
    },
    /// Header timestamp is earlier than the selected parent's past median time.
    TimestampTooEarly {
        /// Timestamp declared by the header (ms).
        timestamp: u64,
        /// Selected parent past median time (ms).
        past_median_time: u64,
    },
    /// Header timestamp exceeds the maximum allowed future drift.
    TimestampTooFarInFuture {
        /// Timestamp declared by the header (ms).
        timestamp: u64,
        /// Maximum permitted timestamp (ms).
        max_allowed: u64,
    },
    /// Header `blue_score` does not match computed GHOSTDAG blue score.
    InvalidBlueScore {
        /// Blue score declared by the header.
        got: u64,
        /// Expected blue score.
        expected: u64,
    },
    /// Header `blue_work` does not match computed GHOSTDAG blue work.
    InvalidBlueWork,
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
            Self::MergesetTooLarge { actual, max } => {
                write!(f, "block mergeset size {actual} exceeds limit {max}")
            }
            Self::MergeDepthViolation(hash) => {
                write!(f, "block violates merge depth bound when merging {hash}")
            }
            Self::FinalityViolation(hash) => {
                write!(f, "block violates finality depth bound when merging {hash}")
            }
            Self::InvalidBits { got, expected } => {
                write!(f, "header bits {got:#x} does not match expected {expected:#x}")
            }
            Self::InvalidDaaScore { got, expected } => {
                write!(f, "header daa_score {got} does not match expected {expected}")
            }
            Self::InvalidUtxoCommitment { got, expected } => {
                write!(
                    f,
                    "header utxo_commitment {got} does not match expected {expected}"
                )
            }
            Self::InvalidAcceptedIdMerkleRoot { got, expected } => {
                write!(
                    f,
                    "header accepted_id_merkle_root {got} does not match expected {expected}"
                )
            }
            Self::InvalidPruningPoint { got, expected } => {
                write!(
                    f,
                    "header pruning_point {got} does not match expected {expected}"
                )
            }
            Self::TimestampTooEarly {
                timestamp,
                past_median_time,
            } => {
                write!(
                    f,
                    "header timestamp {timestamp} is earlier than past median time {past_median_time}"
                )
            }
            Self::TimestampTooFarInFuture {
                timestamp,
                max_allowed,
            } => {
                write!(
                    f,
                    "header timestamp {timestamp} exceeds max allowed future timestamp {max_allowed}"
                )
            }
            Self::InvalidBlueScore { got, expected } => {
                write!(
                    f,
                    "header blue_score {got} does not match expected {expected}"
                )
            }
            Self::InvalidBlueWork => {
                f.write_str("header blue_work does not match computed GHOSTDAG blue work")
            }
        }
    }
}

impl std::error::Error for BlockError {}
