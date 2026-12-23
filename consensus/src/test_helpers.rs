//! Consensus unit test helpers.

use jio_consensus_core::config::params::MAINNET_PARAMS;
use jio_database::MemoryStore;

use crate::consensus::ConsensusEngine;

/// Creates an in-memory [`ConsensusEngine`] initialized with default mainnet parameters.
pub fn init_test_consensus() -> ConsensusEngine<MemoryStore> {
    ConsensusEngine::new(MAINNET_PARAMS, MemoryStore::new()).expect("init consensus")
}
