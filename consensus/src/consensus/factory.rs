//! Factory helpers for constructing [`ConsensusEngine`] over in-memory or disk storage.

use std::path::Path;

use jio_consensus_core::config::params::Params;
use jio_database::{DiskStore, MemoryStore};

use crate::consensus::ConsensusEngine;
use crate::errors::ConsensusError;

#[derive(Debug, Default)]
pub struct ConsensusFactory;

impl ConsensusFactory {
    pub fn new_in_memory(
        params: Params,
    ) -> Result<ConsensusEngine<MemoryStore>, ConsensusError> {
        ConsensusEngine::new(params, MemoryStore::default())
    }

    pub fn open_disk(
        params: Params,
        dir: impl AsRef<Path>,
    ) -> Result<ConsensusEngine<DiskStore>, ConsensusError> {
        let store = DiskStore::open(dir)?;
        ConsensusEngine::new(params, store)
    }
}
