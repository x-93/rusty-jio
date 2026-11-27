use jio_hashes::Hash;
use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum SyncManagerError {
    #[error("Missing block bodies during IBD")]
    MissingBodies,

    #[error("Block not found: {0}")]
    BlockNotFound(String),

    #[error("Block {0} is not in selected parent chain")]
    BlockNotInSelectedParentChain(Hash),

    #[error("Low hash {0} is higher than high hash {1}")]
    LowHashHigherThanHighHash(Hash, Hash),

    #[error("Pruning point {0} is not in chain of {1}")]
    PruningPointNotInChain(Hash, Hash),

    #[error("Locator low hash {0} is not in chain of {1}")]
    LocatorLowHashNotInHighHashChain(Hash, Hash),
}

pub type SyncManagerResult<T> = Result<T, SyncManagerError>;
pub type SyncError = SyncManagerError;
