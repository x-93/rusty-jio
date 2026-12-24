//! Header processor pipeline stage.

use std::sync::Arc;

use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::header::Header;
use jio_database::db::KeyValueStore;
use jio_pow::EpochScratchpad;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::GhostdagData;
use crate::pipeline::header_processor::post_pow_validation::validate_header_pow;
use crate::pipeline::header_processor::pre_ghostdag_validation::validate_header_pre_ghostdag;
use crate::pipeline::header_processor::pre_pow_validation::validate_header_pre_pow;
use crate::processes::ghostdag::protocol::GhostdagManager;
use crate::processes::reachability::tree::ReachabilityTree;

/// Processes and persists block headers through Pre-PoW, PoW, GHOSTDAG, and Reachability.
pub struct HeaderProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
}

impl<'a, S: KeyValueStore> HeaderProcessor<'a, S> {
    pub const fn new(storage: &'a ConsensusStorage<S>, params: &'a Params) -> Self {
        Self { storage, params }
    }

    /// Validates `header` and computes [`GhostdagData`] without mutating storage.
    pub fn validate_header_stage(
        &self,
        header: &Header,
        scratchpad: Arc<EpochScratchpad>,
    ) -> Result<GhostdagData, ConsensusError> {
        validate_header_pre_ghostdag(header, self.params)?;
        validate_header_pre_pow(header, &self.storage.headers)?;
        validate_header_pow(header, scratchpad)?;

        if header.daa_score > 0
            && let Some(vs) = self.storage.virtual_state.get()?
            && header.timestamp < vs.past_median_time
        {
            return Err(
                jio_consensus_core::errors::consensus::ConsensusCoreError::ZeroTimestamp.into(),
            );
        }

        let parents = header.direct_parents();
        let ghostdag_data = GhostdagManager::new(
            self.params.genesis.hash,
            self.params.ghostdag_k,
            Arc::clone(&self.storage.ghostdag),
            Arc::clone(&self.storage.relations),
            Arc::clone(&self.storage.headers),
            Arc::clone(&self.storage.reachability),
        )
        .ghostdag(parents);

        if header.blue_score != ghostdag_data.blue_score
            || header.blue_work != ghostdag_data.blue_work
        {
            return Err(
                jio_consensus_core::errors::consensus::ConsensusCoreError::InvalidHeaderHash.into(),
            );
        }

        Ok(ghostdag_data)
    }

    /// Persists a validated `header` and its [`GhostdagData`] to consensus stores.
    pub fn commit_header(
        &self,
        header: &Header,
        ghostdag_data: &GhostdagData,
    ) -> Result<(), ConsensusError> {
        let parents = header.direct_parents();
        self.storage.headers.insert(header)?;
        self.storage.relations.insert(header.hash, parents)?;
        ReachabilityTree::new(&self.storage.reachability).add_dag_block(
            header.hash,
            ghostdag_data.selected_parent,
            parents,
        )?;
        self.storage.ghostdag.insert(header.hash, ghostdag_data)?;
        self.storage
            .statuses
            .set(header.hash, BlockStatus::StatusHeaderOnly)?;
        Ok(())
    }

    /// Validates `header`, computes [`GhostdagData`], and persists header + DAG metadata.
    pub fn process_header(
        &self,
        header: &Header,
        scratchpad: Arc<EpochScratchpad>,
    ) -> Result<GhostdagData, ConsensusError> {
        let ghostdag_data = self.validate_header_stage(header, scratchpad)?;
        self.commit_header(header, &ghostdag_data)?;
        Ok(ghostdag_data)
    }
}
