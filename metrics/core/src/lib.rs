//! Core telemetry snapshot models and error types for `rusty-jio`.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MetricsError {
    #[error("metrics lock poisoned")]
    LockPoisoned,
    #[error("metrics collection error: {0}")]
    Collection(String),
}

pub type MetricsResult<T> = Result<T, MetricsError>;

/// Point-in-time node & process telemetry snapshot.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct MetricsData {
    pub timestamp_ms: u64,
    pub blocks_submitted: u64,
    pub transactions_submitted: u64,
    pub mempool_size: u64,
    pub peer_count: u64,
    pub virtual_daa_score: u64,
    pub uptime_ms: u64,
}
