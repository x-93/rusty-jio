//! Consensus statistics snapshot.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

/// Block and header counts tracked by consensus.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct BlockCount {
    pub header_count: u64,
    pub block_count: u64,
}

impl BlockCount {
    pub const fn new(block_count: u64, header_count: u64) -> Self {
        Self {
            block_count,
            header_count,
        }
    }
}

/// Virtual-state summary metrics.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct VirtualStateStats {
    /// Number of direct parents of virtual.
    pub num_parents: u32,
    pub daa_score: u64,
    pub bits: u32,
    pub past_median_time: u64,
}

/// Snapshot of consensus DAG state metrics.
#[derive(
    Clone,
    Copy,
    Debug,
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
    /// Block and header counts.
    pub block_counts: BlockCount,
    /// Overall number of current DAG tips.
    pub num_tips: u64,
    /// Virtual-related stats.
    pub virtual_stats: VirtualStateStats,
}
