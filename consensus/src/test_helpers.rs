//! Consensus unit test helpers.

use jio_consensus_core::config::params::MAINNET_PARAMS;
use jio_database::MemoryStore;

use crate::consensus::ConsensusEngine;

/// Easy compact difficulty bits for unit tests so mining completes in microseconds.
pub const TEST_EASY_BITS: u32 = 0x207f_ffff;

/// Creates an in-memory [`ConsensusEngine`] initialized with 1-BPS mainnet parameters
/// and an easy genesis target (`0x207fffff`) suitable for deterministic unit tests.
pub fn init_test_consensus() -> ConsensusEngine<MemoryStore> {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_EASY_BITS;
    params.genesis.daa_score = 0;
    params.genesis.hash = jio_consensus_core::header::Header::from(&params.genesis).hash;
    ConsensusEngine::new(params, MemoryStore::new()).expect("init consensus")
}
