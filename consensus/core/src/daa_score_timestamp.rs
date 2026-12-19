//! DAA score and timestamp pairing helpers.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

/// Snapshot pairing a DAA score with a block timestamp.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct DaaScoreTimestamp {
    /// Difficulty adjustment algorithm score.
    pub daa_score: u64,
    /// Block timestamp in milliseconds.
    pub timestamp: u64,
}
