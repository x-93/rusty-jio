use jio_hashes::Hash;
use thiserror::Error;
use super::sync::SyncError;
use super::traversal::TraversalError;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum ConsensusError {
    #[error("Internal consensus storage error: {0}")]
    StorageError(String),

    #[error("Consensus service shutdown")]
    ServiceTerminated,

    #[error("Block {0} not found")]
    BlockNotFound(Hash),

    #[error("Block {0} is invalid")]
    InvalidBlock(Hash),

    #[error("Unexpected pruning point")]
    UnexpectedPruningPoint,

    #[error("Missing data for block {0}")]
    MissingData(Hash),

    #[error("Sync error: {0}")]
    SyncError(#[from] SyncError),

    #[error("Traversal error: {0}")]
    TraversalError(#[from] TraversalError),
}

pub type ConsensusResult<T> = Result<T, ConsensusError>;
