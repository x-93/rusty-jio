//! Consensus unit test helpers.

use jio_consensus_core::config::params::NetworkParams;
use jio_database::MemoryStore;

use crate::consensus::ConsensusEngine;

/// Creates an in-memory [`ConsensusEngine`] initialized with default testnet parameters.
pub fn init_test_consensus() -> ConsensusEngine<MemoryStore> {
    ConsensusEngine::new(NetworkParams::default(), MemoryStore::new()).expect("init consensus")
}
