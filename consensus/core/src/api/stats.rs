//! Consensus statistics snapshot.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

/// Snapshot of consensus DAG state metrics.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct ConsensusStats {
    /// Total accepted blocks.
    pub block_count: u64,
    /// Total headers in DAG.
    pub header_count: u64,
    /// Current virtual DAA score.
    pub virtual_daa_score: u64,
    /// Current virtual blue score.
    pub virtual_blue_score: u64,
    /// Active pruning point block hash.
    pub pruning_point: Hash,
    /// Number of current DAG tips.
    pub tip_count: u64,
}
