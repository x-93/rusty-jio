//! Consensus engine error definitions.

use std::fmt;

use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::quhash::QuHashError;
use jio_database::DbError;
use jio_hashes::Hash;
use jio_pow::matrix::PowError;

use crate::pipeline::virtual_processor::errors::VirtualProcessorError;
use crate::processes::transaction_validator::errors::TxValidationError;

/// Errors produced by [`crate::ConsensusEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsensusError {
    /// Core header or block structural validation failed.
    Core(ConsensusCoreError),
    /// Underlying storage operation failed.
    Database(DbError),
    /// PoW initialization or parameter decoding failed.
    Pow(PowError),
    /// One or more referenced parent blocks are unknown.
    MissingParent(Hash),
    /// Block proof-of-work failed verification against header target bits.
    InvalidPow,
    /// Block is already recorded in the store.
    DuplicateBlock(Hash),
    /// Virtual processor / UTXO mergeset resolution failed.
    Virtual(VirtualProcessorError),
    /// QuHash UTXO commitment update failed.
    QuHash(QuHashError),
    /// Transaction validation failed.
    TxValidation(TxValidationError),
}

impl fmt::Display for ConsensusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(err) => write!(f, "consensus core error: {err}"),
            Self::Database(err) => write!(f, "consensus storage error: {err}"),
            Self::Pow(err) => write!(f, "consensus PoW error: {err}"),
            Self::MissingParent(hash) => write!(f, "missing parent block: {hash}"),
            Self::InvalidPow => f.write_str("block proof-of-work failed target check"),
            Self::DuplicateBlock(hash) => write!(f, "duplicate block: {hash}"),
            Self::Virtual(err) => write!(f, "virtual processor error: {err}"),
            Self::QuHash(err) => write!(f, "QuHash error: {err}"),
            Self::TxValidation(err) => write!(f, "transaction validation error: {err}"),
        }
    }
}

impl std::error::Error for ConsensusError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Core(err) => Some(err),
            Self::Database(err) => Some(err),
            Self::Pow(err) => Some(err),
            Self::Virtual(err) => Some(err),
            Self::QuHash(err) => Some(err),
            Self::TxValidation(err) => Some(err),
            Self::MissingParent(_) | Self::InvalidPow | Self::DuplicateBlock(_) => None,
        }
    }
}

impl From<ConsensusCoreError> for ConsensusError {
    fn from(value: ConsensusCoreError) -> Self {
        Self::Core(value)
    }
}

impl From<DbError> for ConsensusError {
    fn from(value: DbError) -> Self {
        Self::Database(value)
    }
}

impl From<PowError> for ConsensusError {
    fn from(value: PowError) -> Self {
        Self::Pow(value)
    }
}

impl From<VirtualProcessorError> for ConsensusError {
    fn from(value: VirtualProcessorError) -> Self {
        Self::Virtual(value)
    }
}

impl From<QuHashError> for ConsensusError {
    fn from(value: QuHashError) -> Self {
        Self::QuHash(value)
    }
}

impl From<TxValidationError> for ConsensusError {
    fn from(value: TxValidationError) -> Self {
        Self::TxValidation(value)
    }
}
