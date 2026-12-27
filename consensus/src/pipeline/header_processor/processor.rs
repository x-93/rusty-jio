//! Header processor pipeline stage.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::header::Header;
use jio_database::db::KeyValueStore;
use jio_hashes::Hash;
use jio_pow::EpochScratchpad;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::services::reachability::ReachabilityService;
use crate::model::stores::ghostdag::GhostdagData;
use crate::pipeline::header_processor::post_pow_validation::validate_header_pow;
use crate::pipeline::header_processor::pre_ghostdag_validation::validate_header_pre_ghostdag;
use crate::pipeline::header_processor::pre_pow_validation::validate_header_pre_pow;
use crate::pipeline::pruning_processor::processor::PruningProcessor;
use crate::processes::ghostdag::protocol::GhostdagManager;
use crate::processes::reachability::tree::ReachabilityTree;
use crate::processes::window::compute_window_state;

/// Returns current wall-clock Unix timestamp in milliseconds without panicking.
pub(crate) fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Processes and persists block headers through Pre-PoW, PoW, GHOSTDAG, and Reachability.
pub struct HeaderProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
}

impl<'a, S: KeyValueStore> HeaderProcessor<'a, S> {
    pub const fn new(storage: &'a ConsensusStorage<S>, params: &'a Params) -> Self {
        Self { storage, params }
    }

    /// Validates `header` (including commitments, timestamp bounds, mergeset limit,
    /// merge depth, and finality depth) and computes [`GhostdagData`] without mutating storage.
    pub fn validate_header_stage(
        &self,
        header: &Header,
        scratchpad: Arc<EpochScratchpad>,
    ) -> Result<GhostdagData, ConsensusError> {
        validate_header_pre_ghostdag(header, self.params)?;
        validate_header_pre_pow(header, &self.storage.headers)?;
        validate_header_pow(header, scratchpad)?;

        let parents = header.direct_parents();
        let gd_manager = GhostdagManager::new(
            self.params.genesis.hash,
            self.params.ghostdag_k,
            Arc::clone(&self.storage.ghostdag),
            Arc::clone(&self.storage.relations),
            Arc::clone(&self.storage.headers),
            Arc::clone(&self.storage.reachability),
        );
        let ghostdag_data =
            gd_manager.ghostdag(parents, Some(self.params.mergeset_size_limit))?;

        if header.blue_score != ghostdag_data.blue_score {
            return Err(ConsensusCoreError::from(BlockError::InvalidBlueScore {
                got: header.blue_score,
                expected: ghostdag_data.blue_score,
            })
            .into());
        }
        if header.blue_work != ghostdag_data.blue_work {
            return Err(ConsensusCoreError::from(BlockError::InvalidBlueWork).into());
        }

        let sp = ghostdag_data.selected_parent;
        let sp_compact = self
            .storage
            .headers
            .get_compact(sp)?
            .ok_or(ConsensusError::MissingParent(sp))?;

        // Enforce finality_depth before merge_depth (finality_depth >= merge_depth).
        self.validate_depth_bounds(sp, sp_compact.daa_score, &ghostdag_data)?;

        let expected_daa_score = sp_compact
            .daa_score
            .saturating_add(ghostdag_data.mergeset_size() as u64);
        if header.daa_score != expected_daa_score {
            return Err(ConsensusCoreError::from(BlockError::InvalidDaaScore {
                got: header.daa_score,
                expected: expected_daa_score,
            })
            .into());
        }

        let (expected_bits, sp_pmt) = compute_window_state(
            &self.storage.headers,
            &self.storage.ghostdag,
            self.params,
            sp,
            sp_compact.daa_score,
            sp_compact.bits,
        )?;
        if header.bits != expected_bits {
            return Err(ConsensusCoreError::from(BlockError::InvalidBits {
                got: header.bits,
                expected: expected_bits,
            })
            .into());
        }

        if header.timestamp < sp_pmt {
            return Err(ConsensusCoreError::from(BlockError::TimestampTooEarly {
                timestamp: header.timestamp,
                past_median_time: sp_pmt,
            })
            .into());
        }
        let max_future_ms = self
            .params
            .timestamp_deviation_tolerance(sp_compact.daa_score)
            .saturating_mul(1000);
        let max_allowed_ts = unix_now_ms().saturating_add(max_future_ms);
        if header.timestamp > max_allowed_ts {
            return Err(
                ConsensusCoreError::from(BlockError::TimestampTooFarInFuture {
                    timestamp: header.timestamp,
                    max_allowed: max_allowed_ts,
                })
                .into(),
            );
        }

        let expected_pruning_point = PruningProcessor::new(self.storage, self.params)
            .check_pruning_ready(sp, sp_compact.daa_score)?
            .unwrap_or(self.params.genesis.hash);
        if header.pruning_point != expected_pruning_point {
            return Err(ConsensusCoreError::from(BlockError::InvalidPruningPoint {
                got: header.pruning_point,
                expected: expected_pruning_point,
            })
            .into());
        }

        let expected_utxo_commitment = match self.storage.utxo_commitments.get(sp)? {
            Some(c) => c,
            None => self
                .storage
                .utxo_commitments
                .get(self.params.genesis.hash)?
                .unwrap_or(self.params.genesis.utxo_commitment),
        };
        if header.utxo_commitment != expected_utxo_commitment {
            return Err(ConsensusCoreError::from(BlockError::InvalidUtxoCommitment {
                got: header.utxo_commitment,
                expected: expected_utxo_commitment,
            })
            .into());
        }

        Ok(ghostdag_data)
    }

    fn validate_depth_bounds(
        &self,
        selected_parent: Hash,
        sp_daa_score: u64,
        ghostdag_data: &GhostdagData,
    ) -> Result<(), ConsensusError> {
        let non_sp_mergeset: Vec<Hash> = ghostdag_data
            .unordered_mergeset()
            .filter(|&h| h != selected_parent)
            .collect();
        if non_sp_mergeset.is_empty() {
            return Ok(());
        }

        if let Some(finality_point) =
            self.find_chain_ancestor_at_depth(selected_parent, sp_daa_score, self.params.finality_depth)?
        {
            for &merged in &non_sp_mergeset {
                if !self
                    .storage
                    .reachability
                    .is_dag_ancestor_of(finality_point, merged)?
                {
                    return Err(
                        ConsensusCoreError::from(BlockError::FinalityViolation(merged)).into(),
                    );
                }
            }
        }

        if let Some(merge_root) =
            self.find_chain_ancestor_at_depth(selected_parent, sp_daa_score, self.params.merge_depth)?
        {
            for &merged in &non_sp_mergeset {
                if !self
                    .storage
                    .reachability
                    .is_dag_ancestor_of(merge_root, merged)?
                {
                    return Err(
                        ConsensusCoreError::from(BlockError::MergeDepthViolation(merged)).into(),
                    );
                }
            }
        }

        Ok(())
    }

    fn find_chain_ancestor_at_depth(
        &self,
        selected_parent: Hash,
        sp_daa_score: u64,
        depth: u64,
    ) -> Result<Option<Hash>, ConsensusError> {
        let relative_depth = sp_daa_score.saturating_sub(self.params.genesis.daa_score);
        if relative_depth <= depth {
            return Ok(None);
        }
        let target_daa = sp_daa_score.saturating_sub(depth);
        let mut cursor = selected_parent;
        loop {
            let Some(compact) = self.storage.headers.get_compact(cursor)? else {
                return Ok(None);
            };
            if compact.daa_score <= target_daa {
                return Ok(Some(cursor));
            }
            let Some(gd) = self.storage.ghostdag.get(cursor)? else {
                return Ok(None);
            };
            if gd.selected_parent == Hash::ZERO || gd.selected_parent == cursor {
                return Ok(None);
            }
            cursor = gd.selected_parent;
        }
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
