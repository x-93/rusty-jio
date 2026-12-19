//! Consensus API arguments, counters, statistics, and service trait.

pub mod args;
pub mod counters;
pub mod stats;

use jio_hashes::Hash;

use crate::api::stats::ConsensusStats;
use crate::block::Block;
use crate::errors::consensus::ConsensusCoreError;
use crate::header::Header;

/// Core synchronous consensus API implemented by node consensus engines.
pub trait ConsensusApi {
    /// Validates and submits a full [`Block`], returning its canonical block [`Hash`].
    fn validate_and_insert_block(&self, block: &Block) -> Result<Hash, ConsensusCoreError>;

    /// Validates a standalone [`Header`].
    fn validate_header(&self, header: &Header) -> Result<(), ConsensusCoreError>;

    /// Returns `true` if `hash` is already known to consensus.
    fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusCoreError>;

    /// Returns current DAG summary statistics.
    fn get_stats(&self) -> Result<ConsensusStats, ConsensusCoreError>;
}
