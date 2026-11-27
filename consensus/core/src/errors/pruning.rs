use jio_hashes::Hash;
use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum PruningError {
    #[error("Pruning point not found")]
    PruningPointNotFound,

    #[error("Past pruning point")]
    PastPruningPoint,
}

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum PruningImportError {
    #[error("Pruning point not found")]
    PruningPointNotFound,

    #[error("Past pruning point")]
    PastPruningPoint,

    #[error("Proof validation failed: {0}")]
    ProofValidationFailed(String),

    #[error("Import error: {0}")]
    ImportError(String),

    #[error("Pruning proof wrong block level for block {0}: expected >= {2}, calculated {1}")]
    PruningProofWrongBlockLevel(Hash, u8, u8),

    #[error("Pruning proof header {0} has no known parents at level {1}")]
    PruningProofHeaderWithNoKnownParents(Hash, u8),

    #[error("Pruning proof duplicate header {0} at level {1}")]
    PruningProofDuplicateHeaderAtLevel(Hash, u8),

    #[error("Pruning proof missing block at depth M from next level ({0} from {1})")]
    PruningProofMissingBlockAtDepthMFromNextLevel(u8, u8),

    #[error("Pruning proof misses blocks below pruning point {0} at level {1}")]
    PruningProofMissesBlocksBelowPruningPoint(Hash, u8),

    #[error("Pruning proof selected tip {0} is not the pruning point at level {1}")]
    PruningProofSelectedTipIsNotThePruningPoint(Hash, u8),

    #[error("Pruning proof selected tip {0} is not parent of pruning point at level {1}")]
    PruningProofSelectedTipNotParentOfPruningPoint(Hash, u8),

    #[error("Pruning proof has insufficient blue work")]
    PruningProofInsufficientBlueWork,

    #[error("Pruning proof does not have enough headers")]
    PruningProofNotEnoughHeaders,

    #[error("Imported multiset hash {1} does not match pruning point header commitment {0}")]
    ImportedMultisetHashMismatch(Hash, Hash),

    #[error("New pruning point contains transaction errors")]
    NewPruningPointTxErrors,

    #[error("Pruning proof does not have enough levels, expected {0}")]
    ProofNotEnoughLevels(usize),

    #[error("Rule error during pruning import: {0}")]
    RuleError(#[from] crate::errors::RuleError),
}

pub type PruningImportResult<T> = Result<T, PruningImportError>;
