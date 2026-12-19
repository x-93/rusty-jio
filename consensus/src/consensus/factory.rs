//! Consensus engine factory.

use jio_consensus_core::config::params::NetworkParams;
use jio_database::KeyValueStore;

use crate::consensus::ConsensusEngine;
use crate::errors::ConsensusError;

/// Instantiates a [`ConsensusEngine`] from `params` and `store`.
pub fn create_consensus<S: KeyValueStore>(
    params: NetworkParams,
    store: S,
) -> Result<ConsensusEngine<S>, ConsensusError> {
    ConsensusEngine::new(params, store)
}
