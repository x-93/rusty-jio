//! Pruning point and pruning proof data types.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

use crate::header::Header;

/// Pruning point summary.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct PruningPoint {
    /// Hash of the pruning point block.
    pub hash: Hash,
    /// DAA score of the pruning point.
    pub daa_score: u64,
}

/// Ordered sequence of historical pruning point headers.
pub type PruningPointsList = Vec<Header>;

/// Multi-level superblock proof certifying the selected pruning point (`[level] -> headers`).
pub type PruningPointProof = Vec<Vec<Header>>;
