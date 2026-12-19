//! Consensus API request arguments.

use jio_hashes::Hash;

use crate::block::Block;

/// Arguments for querying block headers from a DAG starting point.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GetHeadersArgs {
    /// Starting block hash (`None` / `ZERO_HASH` starts from genesis).
    pub start_hash: Option<Hash>,
    /// Maximum headers to return.
    pub limit: usize,
    /// Number of headers to skip.
    pub offset: usize,
}

/// Arguments for submitting a block to consensus validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitBlockArgs {
    /// Candidate block to validate and insert.
    pub block: Block,
    /// Whether blocks violating DAA windows are permitted (e.g. trusted/sim mode).
    pub allow_non_daa_blocks: bool,
}
