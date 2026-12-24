//! Consensus API arguments, counters, statistics, and service trait.

pub mod args;
pub mod counters;
pub mod stats;

use std::sync::Arc;

use jio_hashes::Hash;

pub use self::stats::{BlockCount, ConsensusStats, VirtualStateStats};
use crate::acceptance_data::AcceptanceData;
use crate::block::Block;
use crate::blockstatus::BlockStatus;
use crate::errors::consensus::ConsensusCoreError;
use crate::header::Header;
use crate::mass::calc_tx_compute_mass;
use crate::tx::Transaction;

/// Core consensus API implemented by node consensus engines.
pub trait ConsensusApi: Send + Sync {
    /// Validates and submits a full [`Block`], returning its canonical block [`Hash`].
    fn validate_and_insert_block(&self, block: &Block) -> Result<Hash, ConsensusCoreError>;

    /// Validates a standalone [`Header`].
    fn validate_header(&self, header: &Header) -> Result<(), ConsensusCoreError>;

    /// Returns `true` if `hash` is already known to consensus.
    fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusCoreError>;

    /// Returns current DAG summary statistics.
    fn get_stats(&self) -> Result<ConsensusStats, ConsensusCoreError>;

    /// Estimates current block and header counts.
    fn estimate_block_count(&self) -> Result<BlockCount, ConsensusCoreError>;

    /// Validates `tx` against the current virtual UTXO set, returning `(overall_mass, fee)`.
    fn validate_mempool_transaction(
        &self,
        tx: &Transaction,
    ) -> Result<(u64, u64), ConsensusCoreError>;

    /// Computes the compute mass of `tx`.
    fn calculate_transaction_compute_mass(&self, tx: &Transaction) -> u64 {
        calc_tx_compute_mass(tx)
    }

    /// Returns the current virtual DAA score.
    fn get_virtual_daa_score(&self) -> Result<u64, ConsensusCoreError>;

    /// Returns the current virtual difficulty `bits`.
    fn get_virtual_bits(&self) -> Result<u32, ConsensusCoreError>;

    /// Returns the current virtual past median time in milliseconds.
    fn get_virtual_past_median_time(&self) -> Result<u64, ConsensusCoreError>;

    /// Returns the current virtual selected-parent (sink) hash.
    fn get_sink(&self) -> Result<Hash, ConsensusCoreError>;

    /// Returns the timestamp (in ms) of the current sink block.
    fn get_sink_timestamp(&self) -> Result<u64, ConsensusCoreError>;

    /// Returns the current DAG tip hashes.
    fn get_tips(&self) -> Result<Vec<Hash>, ConsensusCoreError>;

    /// Returns the number of current DAG tips.
    fn get_tips_len(&self) -> Result<usize, ConsensusCoreError> {
        Ok(self.get_tips()?.len())
    }

    /// Returns the [`Header`] for `hash` if stored.
    fn get_header(&self, hash: Hash) -> Result<Option<Arc<Header>>, ConsensusCoreError>;

    /// Returns the full [`Block`] for `hash` if stored.
    fn get_block(&self, hash: Hash) -> Result<Option<Block>, ConsensusCoreError>;

    /// Returns direct parent hashes of `hash` if stored.
    fn get_block_parents(&self, hash: Hash) -> Result<Option<Arc<Vec<Hash>>>, ConsensusCoreError>;

    /// Returns direct child hashes of `hash` if stored.
    fn get_block_children(&self, hash: Hash) -> Result<Option<Vec<Hash>>, ConsensusCoreError>;

    /// Returns the [`BlockStatus`] for `hash` if stored.
    fn get_block_status(&self, hash: Hash) -> Result<Option<BlockStatus>, ConsensusCoreError>;

    /// Returns the [`AcceptanceData`] for `hash` if stored.
    fn get_block_acceptance_data(
        &self,
        hash: Hash,
    ) -> Result<Option<Arc<AcceptanceData>>, ConsensusCoreError>;

    /// Returns `true` if `low` is a selected-chain ancestor of `high`.
    fn is_chain_ancestor_of(&self, low: Hash, high: Hash) -> Result<bool, ConsensusCoreError>;

    /// Returns the active pruning point hash.
    fn pruning_point(&self) -> Hash;

    /// Returns `true` if the node is synced or close to being synced.
    fn is_nearly_synced(&self) -> bool {
        true
    }

    /// Returns the genesis block timestamp in milliseconds.
    fn creation_timestamp(&self) -> u64;
}

/// Shared trait-object handle to a [`ConsensusApi`] implementation.
pub type DynConsensus = Arc<dyn ConsensusApi>;
