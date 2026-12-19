//! DAG traversal error types.

use std::fmt;

use jio_hashes::Hash;

/// Errors produced while traversing the BlockDAG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraversalError {
    /// Referenced block was not found in DAG traversal state.
    MissingBlock(Hash),
    /// Cycle detected while walking DAG parent edges.
    CyclicDagDetected(Hash),
    /// Traversal exceeded the configured mergeset or window bound.
    WindowSizeExceeded(usize),
}

impl fmt::Display for TraversalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingBlock(hash) => write!(f, "missing block in DAG traversal: {hash}"),
            Self::CyclicDagDetected(hash) => {
                write!(f, "cyclic parent relation detected at block: {hash}")
            }
            Self::WindowSizeExceeded(limit) => {
                write!(f, "DAG traversal exceeded window limit of {limit} blocks")
            }
        }
    }
}

impl std::error::Error for TraversalError {}
