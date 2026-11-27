use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum TraversalError {
    #[error("Reached maximum DAG traversal depth")]
    MaxDepthExceeded,

    #[error("Reached max traversal allowed: {0} items, limit {1}")]
    ReachedMaxTraversalAllowed(u64, u64),

    #[error("Past pruning point")]
    PastPruningPoint,

    #[error("General traversal error: {0}")]
    General(String),
}

pub type TraversalResult<T> = Result<T, TraversalError>;
