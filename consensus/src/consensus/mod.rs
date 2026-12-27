//! Consensus engine implementation and lifecycle management.

pub mod cache_policy_builder;
pub mod ctl;
pub mod factory;
pub mod services;
pub mod storage;
#[cfg(test)]
pub mod test_consensus;
pub mod utxo_set_override;

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use jio_consensus_core::{
    acceptance_data::AcceptanceData,
    block::Block,
    blockstatus::BlockStatus,
    config::params::Params,
    constants::BLOCK_VERSION,
    errors::block::BlockError,
    errors::config::ConfigError,
    errors::consensus::ConsensusCoreError,
    header::Header,
    quhash::{QuHash, QuHashError, UtxoQuHashExtensions, calc_utxo_entry_digest},
    tx::Transaction,
    utxo::{utxo_diff::UtxoDiff, utxo_view::ComposedUtxoView},
};
use jio_consensus_notify::notification::Notification;
use jio_core::{CoreError, Service};

use crate::consensus::cache_policy_builder::CachePolicyBuilder;
use crate::consensus::services::ConsensusServices;
use crate::consensus::storage::ConsensusStorage;
use crate::pipeline::deps_manager::DepsManager;
use crate::pipeline::header_processor::processor::HeaderProcessor;
use crate::pipeline::monitor::PipelineMonitor;
use crate::pipeline::pruning_processor::processor::PruningProcessor;
use crate::pipeline::virtual_processor::VirtualProcessor;
use jio_database::{DbError, KeyValueStore};
use jio_hashes::Hash;
use jio_pow::EpochScratchpad;

use crate::errors::ConsensusError;
use crate::model::stores::acceptance_data::DbAcceptanceDataStore;
use crate::model::stores::block_transactions::DbBlockTransactionsStore;
use crate::model::stores::ghostdag::{DbGhostdagStore, GhostdagData};
use crate::model::stores::headers::DbHeadersStore;
use crate::model::stores::reachability::DbReachabilityStore;
use crate::model::stores::relations::DbRelationsStore;
use crate::model::stores::statuses::DbStatusesStore;
use crate::model::stores::tips::DbTipsStore;
use crate::model::stores::utxo_diffs::DbUtxoDiffsStore;
use crate::model::stores::utxo_multisets::DbUtxoMultisetsStore;
use crate::model::stores::utxo_set::DbUtxoSetStore;
use crate::model::stores::virtual_state::{DbVirtualStateStore, VirtualState};
use crate::pipeline::header_processor::post_pow_validation::validate_header_pow;
use crate::pipeline::header_processor::pre_pow_validation::validate_header_pre_pow;
use crate::pipeline::header_processor::processor::unix_now_ms;
use crate::processes::coinbase::calc_block_subsidy;
use crate::processes::ghostdag::ordering::SortableBlock;
use crate::processes::ghostdag::protocol::GhostdagManager;
use crate::processes::reachability::inquirer::ReachabilityInquirer;
use crate::processes::reachability::tree::ReachabilityTree;
use crate::processes::window::compute_window_state;

/// Maximum number of 4 MiB PoW epoch scratchpads retained in RAM (16 MiB cap).
const MAX_CACHED_EPOCHS: usize = 4;

/// Stateful consensus engine backed by a [`KeyValueStore`].
#[derive(Debug)]
pub struct ConsensusEngine<S: KeyValueStore> {
    params: Params,
    store: Arc<S>,
    storage: ConsensusStorage<S>,
    services: ConsensusServices<S>,
    headers: Arc<DbHeadersStore<S>>,
    statuses: Arc<DbStatusesStore<S>>,
    relations: Arc<DbRelationsStore<S>>,
    reachability: Arc<DbReachabilityStore<S>>,
    ghostdag: Arc<DbGhostdagStore<S>>,
    tips: Arc<DbTipsStore<S>>,
    block_txs: Arc<DbBlockTransactionsStore<S>>,
    acceptance_data: Arc<DbAcceptanceDataStore<S>>,
    utxo_diffs: Arc<DbUtxoDiffsStore<S>>,
    utxo_commitments: Arc<DbUtxoMultisetsStore<S>>,
    utxo_set: Arc<DbUtxoSetStore<S>>,
    virtual_state: Arc<DbVirtualStateStore<S>>,
    quhash: RwLock<QuHash>,
    epoch_cache: RwLock<VecDeque<(Hash, Arc<EpochScratchpad>)>>,
    deps_manager: Arc<DepsManager>,
    pipeline_monitor: Arc<PipelineMonitor>,
    block_write_lock: Mutex<()>,
    running: bool,
}

impl<S: KeyValueStore> ConsensusEngine<S> {
    /// Creates a new [`ConsensusEngine`] and initializes the genesis DAG state.
    pub fn new(params: Params, store: S) -> Result<Self, ConsensusError> {
        if params.target_time_per_block == 0 {
            return Err(ConsensusCoreError::from(ConfigError::InvalidTargetBlockTime).into());
        }
        if params.ghostdag_k == 0 {
            return Err(ConsensusCoreError::from(ConfigError::InvalidGhostdagK).into());
        }
        if params.legacy_difficulty_window_size == 0 || params.sampled_difficulty_window_size == 0 {
            return Err(ConsensusCoreError::from(ConfigError::InvalidDifficultyWindow).into());
        }
        if params.pruning_depth <= params.finality_depth {
            return Err(ConsensusCoreError::from(ConfigError::InvalidPruningDepth {
                pruning_depth: params.pruning_depth,
                finality_depth: params.finality_depth,
            })
            .into());
        }
        let store = Arc::new(store);
        let storage = ConsensusStorage::new(Arc::clone(&store), &CachePolicyBuilder::default());
        let services = ConsensusServices::new(&storage);

        let headers = Arc::clone(&storage.headers);
        let statuses = Arc::clone(&storage.statuses);
        let relations = Arc::clone(&storage.relations);
        let reachability = Arc::clone(&storage.reachability);
        let ghostdag = Arc::clone(&storage.ghostdag);
        let tips = Arc::clone(&storage.tips);
        let block_txs = Arc::clone(&storage.block_txs);
        let acceptance_data = Arc::clone(&storage.acceptance_data);
        let utxo_diffs = Arc::clone(&storage.utxo_diffs);
        let utxo_commitments = Arc::clone(&storage.utxo_commitments);
        let utxo_set = Arc::clone(&storage.utxo_set);
        let virtual_state = Arc::clone(&storage.virtual_state);

        let genesis_block = Block::from(&params.genesis);
        let mut quhash = QuHash::new();
        let already_initialized =
            virtual_state.get()?.is_some() && headers.has(params.genesis.hash)?;

        if already_initialized {
            for (outpoint, entry) in utxo_set.entries()? {
                quhash.add_utxo(&outpoint, &entry)?;
            }
        } else {
            let genesis_gd = GhostdagData::default();
            let genesis_utxo_commitment = quhash.finalize();

            headers.insert(&genesis_block.header)?;
            statuses.set(params.genesis.hash, BlockStatus::StatusUTXOValid)?;
            relations.insert(params.genesis.hash, &[])?;
            ReachabilityTree::new(&reachability).init_origin(params.genesis.hash)?;
            ghostdag.insert(params.genesis.hash, &genesis_gd)?;
            tips.set(&[params.genesis.hash])?;
            block_txs.insert(params.genesis.hash, &genesis_block.transactions)?;
            utxo_commitments.insert(params.genesis.hash, genesis_utxo_commitment)?;
            let genesis_virtual_gd = GhostdagManager::new(
                params.genesis.hash,
                params.ghostdag_k,
                Arc::clone(&ghostdag),
                Arc::clone(&relations),
                Arc::clone(&headers),
                Arc::clone(&reachability),
            )
            .ghostdag(&[params.genesis.hash], None)?;
            virtual_state.set(&VirtualState {
                parents: vec![params.genesis.hash],
                daa_score: genesis_block.header.daa_score,
                bits: genesis_block.header.bits,
                past_median_time: genesis_block.header.timestamp,
                ghostdag_data: genesis_virtual_gd,
                utxo_commitment: genesis_utxo_commitment,
            })?;
        }

        Ok(Self {
            params,
            store,
            storage,
            services,
            headers,
            statuses,
            relations,
            reachability,
            ghostdag,
            tips,
            block_txs,
            acceptance_data,
            utxo_diffs,
            utxo_commitments,
            utxo_set,
            virtual_state,
            quhash: RwLock::new(quhash),
            epoch_cache: RwLock::new(VecDeque::with_capacity(MAX_CACHED_EPOCHS)),
            deps_manager: Arc::new(DepsManager::new()),
            pipeline_monitor: Arc::new(PipelineMonitor::new()),
            block_write_lock: Mutex::new(()),
            running: false,
        })
    }

    /// Returns the consensus pipeline dependency manager.
    pub fn deps_manager(&self) -> &Arc<DepsManager> {
        &self.deps_manager
    }

    /// Returns the consensus pipeline telemetry monitor.
    pub fn pipeline_monitor(&self) -> &Arc<PipelineMonitor> {
        &self.pipeline_monitor
    }

    /// Returns the consensus storage bundle.
    pub const fn storage(&self) -> &ConsensusStorage<S> {
        &self.storage
    }

    /// Returns the consensus service registry.
    pub const fn services(&self) -> &ConsensusServices<S> {
        &self.services
    }

    /// Returns the active [`Params`].
    pub const fn params(&self) -> &Params {
        &self.params
    }

    /// Validates a non-coinbase transaction against the current UTXO set and virtual state,
    /// returning `(compute_mass, fee_sompi)`.
    pub fn validate_mempool_tx(
        &self,
        tx: &jio_consensus_core::tx::Transaction,
    ) -> Result<(u64, u64), ConsensusError> {
        let vs = self
            .get_virtual_state()?
            .ok_or(ConsensusError::Core(ConsensusCoreError::MissingParents))?;
        let next_daa = vs.daa_score.saturating_add(1);
        let pop = jio_consensus_core::utxo::utxo_view::populate_tx_from_view(&*self.utxo_set, tx)
            .map_err(|e| {
                ConsensusError::Virtual(
                    crate::pipeline::virtual_processor::errors::VirtualProcessorError::Utxo(e),
                )
            })?;
        crate::processes::transaction_validator::tx_validation_not_utxo_related::validate_tx_not_utxo_related(
            tx,
            next_daa,
            vs.past_median_time,
        )
        .map_err(ConsensusError::TxValidation)?;
        let fee = crate::processes::transaction_validator::transaction_validator_populated::validate_populated_transaction(
            &pop,
            next_daa,
            self.params.coinbase_maturity,
        )
        .map_err(ConsensusError::TxValidation)?;
        let mass = jio_consensus_core::mass::calc_tx_compute_mass(tx);
        Ok((mass, fee))
    }

    /// Returns the active PoW epoch seed (anchored at genesis until DAA epoch rotation).
    pub const fn epoch_seed(&self) -> Hash {
        self.params.genesis.hash
    }

    /// Returns current unreferenced DAG tip hashes.
    pub fn dag_tips(&self) -> Result<Vec<Hash>, ConsensusError> {
        Ok(self.tips.get()?)
    }

    /// Returns stored [`GhostdagData`] for `hash`.
    pub fn ghostdag_data(&self, hash: &Hash) -> Result<Option<GhostdagData>, ConsensusError> {
        Ok(self.ghostdag.get(*hash)?)
    }

    /// Returns the stored QuHash UTXO commitment for `hash`, if recorded.
    pub fn utxo_commitment(&self, hash: &Hash) -> Result<Option<Hash>, ConsensusError> {
        Ok(self.utxo_commitments.get(*hash)?)
    }

    /// Returns stored [`AcceptanceData`] for `hash`, if recorded.
    pub fn acceptance_data(&self, hash: &Hash) -> Result<Option<AcceptanceData>, ConsensusError> {
        Ok(self.acceptance_data.get(*hash)?)
    }

    /// Returns the current persisted [`VirtualState`].
    pub fn virtual_state(&self) -> Result<Option<VirtualState>, ConsensusError> {
        Ok(self.virtual_state.get()?)
    }

    /// Returns a reference to the persisted virtual [`DbUtxoSetStore`].
    pub fn utxo_set(&self) -> &DbUtxoSetStore<S> {
        &self.utxo_set
    }

    /// Returns a [`ReachabilityInquirer`] over the consensus reachability store.
    pub fn reachability_inquirer(&self) -> ReachabilityInquirer<'_, S> {
        ReachabilityInquirer::new(&self.reachability)
    }

    /// Returns a cached 4 MiB [`EpochScratchpad`] for `epoch_seed`, building outside the lock
    /// on a cache miss and retaining at most [`MAX_CACHED_EPOCHS`] entries.
    pub fn epoch_scratchpad(
        &self,
        epoch_seed: Hash,
    ) -> Result<Arc<EpochScratchpad>, ConsensusError> {
        {
            let guard = self.epoch_cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some((_, pad)) = guard.iter().find(|(seed, _)| *seed == epoch_seed) {
                return Ok(Arc::clone(pad));
            }
        }

        // Generate 4 MiB XOF scratchpad outside the lock so concurrent readers are not blocked.
        let built = Arc::new(EpochScratchpad::new(epoch_seed));
        let mut guard = self
            .epoch_cache
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        if let Some(pos) = guard.iter().position(|(seed, _)| *seed == epoch_seed)
            && let Some(entry) = guard.remove(pos)
        {
            let pad = Arc::clone(&entry.1);
            guard.push_back(entry);
            return Ok(pad);
        }
        if guard.len() >= MAX_CACHED_EPOCHS {
            guard.pop_front();
        }
        guard.push_back((epoch_seed, Arc::clone(&built)));
        Ok(built)
    }

    /// Validates a block [`Header`] against structural rules, cached hash integrity,
    /// parent existence, and epoch-cached D2 PoW.
    pub fn validate_header(&self, header: &Header) -> Result<(), ConsensusError> {
        if header.version != BLOCK_VERSION {
            return Err(ConsensusCoreError::UnsupportedVersion(header.version).into());
        }
        if header.hash != jio_consensus_core::hashing::header::hash(header) {
            return Err(ConsensusCoreError::InvalidHeaderHash.into());
        }
        if header.timestamp == 0 {
            return Err(ConsensusCoreError::ZeroTimestamp.into());
        }
        let parents = header.direct_parents();
        if parents.is_empty() {
            return Err(ConsensusCoreError::MissingParents.into());
        }
        let max_parents = usize::from(self.params.max_block_parents);
        if parents.len() > max_parents {
            return Err(ConsensusCoreError::from(BlockError::TooManyParents {
                actual: parents.len(),
                max: max_parents,
            })
            .into());
        }
        validate_header_pre_pow(header, &self.headers)?;
        let max_tolerance_ms = self
            .params
            .legacy_timestamp_deviation_tolerance
            .max(self.params.new_timestamp_deviation_tolerance)
            .saturating_mul(1000);
        let max_allowed_ts = unix_now_ms().saturating_add(max_tolerance_ms);
        if header.timestamp > max_allowed_ts {
            return Err(
                ConsensusCoreError::from(BlockError::TimestampTooFarInFuture {
                    timestamp: header.timestamp,
                    max_allowed: max_allowed_ts,
                })
                .into(),
            );
        }
        let scratchpad = self.epoch_scratchpad(self.epoch_seed())?;
        validate_header_pow(header, scratchpad)
    }

    /// Computes the [`UtxoDiff`] transforming `from_sp`'s UTXO set into `to_sp`'s UTXO set
    /// along selected-parent chains (returns an empty diff immediately when `from_sp == to_sp`).
    fn compute_chain_utxo_diff(
        &self,
        from_sp: Hash,
        to_sp: Hash,
    ) -> Result<UtxoDiff, ConsensusError> {
        if from_sp == to_sp {
            return Ok(UtxoDiff::default());
        }

        let mut from_path = Vec::new();
        let mut to_path = Vec::new();
        let mut from_seen = HashSet::new();
        let mut to_seen = HashSet::new();
        let mut from_cur = from_sp;
        let mut to_cur = to_sp;
        from_seen.insert(from_cur);
        to_seen.insert(to_cur);

        let lca = loop {
            if to_seen.contains(&from_cur) {
                break from_cur;
            }
            if from_seen.contains(&to_cur) {
                break to_cur;
            }
            let mut advanced = false;
            if from_cur != Hash::ZERO && from_cur != self.params.genesis.hash {
                let next = self
                    .ghostdag
                    .get(from_cur)?
                    .map(|gd| gd.selected_parent)
                    .unwrap_or(Hash::ZERO);
                from_path.push(from_cur);
                from_cur = next;
                from_seen.insert(from_cur);
                advanced = true;
            }
            if to_cur != Hash::ZERO && to_cur != self.params.genesis.hash {
                let next = self
                    .ghostdag
                    .get(to_cur)?
                    .map(|gd| gd.selected_parent)
                    .unwrap_or(Hash::ZERO);
                to_path.push(to_cur);
                to_cur = next;
                to_seen.insert(to_cur);
                advanced = true;
            }
            if !advanced {
                break self.params.genesis.hash;
            }
        };

        // Trim paths strictly above `lca`.
        if let Some(pos) = from_path.iter().position(|&h| h == lca) {
            from_path.truncate(pos);
        }
        if let Some(pos) = to_path.iter().position(|&h| h == lca) {
            to_path.truncate(pos);
        }

        let mut combined = UtxoDiff::default();
        for hash in from_path {
            if let Some(diff) = self.utxo_diffs.get(hash)? {
                combined.with_diff_in_place(&diff.reversed()).map_err(|e| {
                    ConsensusError::Core(ConsensusCoreError::Utxo(e))
                })?;
            }
        }
        for hash in to_path.into_iter().rev() {
            if let Some(diff) = self.utxo_diffs.get(hash)? {
                combined.with_diff_in_place(&diff).map_err(|e| {
                    ConsensusError::Core(ConsensusCoreError::Utxo(e))
                })?;
            }
        }
        Ok(combined)
    }

    /// Validates and atomically records a [`Block`] through the staged pipeline
    /// (`HeaderProcessor` -> body validation -> UTXO/coinbase preparation -> atomic commit).
    pub fn submit_block(&self, block: &Block) -> Result<Hash, ConsensusError> {
        let _write_guard = self
            .block_write_lock
            .lock()
            .map_err(|_| DbError::LockPoisoned)?;
        let hash = jio_consensus_core::hashing::header::hash(&block.header);
        if block.header.hash != hash {
            return Err(ConsensusCoreError::InvalidHeaderHash.into());
        }
        if self.headers.has(hash)? {
            return Err(ConsensusError::DuplicateBlock(hash));
        }

        let scratchpad = self.epoch_scratchpad(self.epoch_seed())?;
        let header_processor = HeaderProcessor::new(&self.storage, &self.params);

        // === Phase 1: Pure validation (zero writes to any store or QuHash) ===
        let ghostdag_data =
            header_processor.validate_header_stage(&block.header, scratchpad)?;
        crate::pipeline::body_processor::body_validation_in_isolation::validate_body_in_isolation(
            block,
        )?;
        crate::pipeline::body_processor::body_validation_in_context::validate_body_in_context(
            block,
            &self.params,
        )?;

        let old_tips = self.tips.get()?;
        let old_vs = self.virtual_state.get()?;
        let gd_manager = GhostdagManager::new(
            self.params.genesis.hash,
            self.params.ghostdag_k,
            Arc::clone(&self.ghostdag),
            Arc::clone(&self.relations),
            Arc::clone(&self.headers),
            Arc::clone(&self.reachability),
        );
        let old_virtual_sp = if old_tips.is_empty() {
            self.params.genesis.hash
        } else {
            gd_manager.find_selected_parent(old_tips.iter().copied())?
        };
        let old_virtual_blue_work = self
            .ghostdag
            .get(old_virtual_sp)?
            .map(|gd| gd.blue_work)
            .unwrap_or_default();

        let becomes_virtual_tip = SortableBlock::new(hash, ghostdag_data.blue_work)
            > SortableBlock::new(old_virtual_sp, old_virtual_blue_work);

        let sp = ghostdag_data.selected_parent;
        let sp_compact = self
            .headers
            .get_compact(sp)?
            .ok_or(ConsensusError::MissingParent(sp))?;
        let (_, sp_pmt) = compute_window_state(
            &self.headers,
            &self.ghostdag,
            &self.params,
            sp,
            sp_compact.daa_score,
            sp_compact.bits,
        )?;

        let rebase_diff = self.compute_chain_utxo_diff(old_virtual_sp, sp)?;
        let base_view = ComposedUtxoView::new(&*self.utxo_set, &rebase_diff);
        let prepared = VirtualProcessor::new(&self.storage, &self.params, &self.quhash)
            .prepare_block(block, &ghostdag_data, &base_view, sp_pmt)?;

        let (total_virtual_diff, maybe_new_vs_window) = if becomes_virtual_tip {
            let total_diff = rebase_diff
                .with_diff(&prepared.resolution.utxo_diff)
                .map_err(|e| ConsensusError::Core(ConsensusCoreError::Utxo(e)))?;
            let qh_guard = self.quhash.read().map_err(|_| DbError::LockPoisoned)?;
            preflight_quhash_diff(&qh_guard, &total_diff)?;
            drop(qh_guard);
            (Some(total_diff), Some(()))
        } else {
            (None, None)
        };

        // === Phase 2: Commit (all validation succeeded) ===
        header_processor.commit_header(&block.header, &ghostdag_data)?;
        self.pipeline_monitor.inc_headers();

        self.storage.block_txs.insert(hash, &block.transactions)?;
        self.pipeline_monitor.inc_bodies();

        self.storage
            .utxo_diffs
            .insert(hash, &prepared.resolution.utxo_diff)?;
        self.storage
            .acceptance_data
            .insert(hash, &prepared.resolution.acceptance_data)?;

        let new_tips = self
            .storage
            .tips
            .add_tip(hash, block.header.direct_parents())?;
        self.storage
            .statuses
            .set(hash, BlockStatus::StatusUTXOValid)?;

        let virtual_gd = gd_manager.ghostdag(&new_tips, None)?;

        let (next_vs_sp, next_vs_daa, next_vs_bits, next_vs_pmt, next_vs_commitment) =
            if let (Some(total_diff), Some(())) = (total_virtual_diff, maybe_new_vs_window) {
                let mut qh = self.quhash.write().map_err(|_| DbError::LockPoisoned)?;
                preflight_quhash_diff(&qh, &total_diff)?;
                self.storage.utxo_set.apply_diff(&total_diff)?;
                qh.apply_utxo_diff(&total_diff)?;
                let new_commitment = qh.finalize();
                drop(qh);

                self.storage
                    .utxo_commitments
                    .insert(hash, new_commitment)?;
                let (next_bits, past_median_time) = compute_window_state(
                    &self.headers,
                    &self.ghostdag,
                    &self.params,
                    hash,
                    block.header.daa_score,
                    block.header.bits,
                )?;
                (
                    hash,
                    block.header.daa_score,
                    next_bits,
                    past_median_time,
                    new_commitment,
                )
            } else {
                // Side-chain block: NEVER mutate global utxo_set/quhash or overwrite tip metrics.
                let preserved = old_vs.ok_or(ConsensusError::MissingParent(old_virtual_sp))?;
                (
                    old_virtual_sp,
                    preserved.daa_score,
                    preserved.bits,
                    preserved.past_median_time,
                    preserved.utxo_commitment,
                )
            };

        self.virtual_state.set(&VirtualState {
            parents: new_tips,
            daa_score: next_vs_daa,
            bits: next_vs_bits,
            past_median_time: next_vs_pmt,
            ghostdag_data: virtual_gd,
            utxo_commitment: next_vs_commitment,
        })?;
        self.pipeline_monitor.inc_virtual();

        let _ = PruningProcessor::new(&self.storage, &self.params)
            .check_pruning_ready(next_vs_sp, next_vs_daa)?;
        self.pipeline_monitor.inc_pruning();

        let _note = Notification::BlockAdded { hash };
        Ok(hash)
    }

    /// Submits `block`, queueing it in [`DepsManager`] if a parent is missing (after
    /// verifying PoW so zero-PoW blocks cannot flood the orphan pool) and draining any
    /// ready orphan children once `block` is accepted.
    pub fn submit_block_or_queue_orphan(&self, block: &Block) -> Result<Vec<Hash>, ConsensusError> {
        match self.submit_block(block) {
            Ok(accepted_hash) => {
                let mut accepted = vec![accepted_hash];
                let mut queue = std::collections::VecDeque::from(
                    self.deps_manager.take_ready_children(accepted_hash),
                );
                while let Some(child) = queue.pop_front() {
                    match self.submit_block(&child) {
                        Ok(ch) => {
                            accepted.push(ch);
                            for next in self.deps_manager.take_ready_children(ch) {
                                queue.push_back(next);
                            }
                        }
                        Err(ConsensusError::MissingParent(next_missing)) => {
                            self.deps_manager.register_orphan(next_missing, child);
                        }
                        Err(_) => {}
                    }
                }
                Ok(accepted)
            }
            Err(ConsensusError::MissingParent(missing)) => {
                let scratchpad = self.epoch_scratchpad(self.epoch_seed())?;
                validate_header_pow(&block.header, scratchpad)?;
                self.deps_manager.register_orphan(missing, block.clone());
                self.pipeline_monitor.inc_orphans();
                Err(ConsensusError::MissingParent(missing))
            }
            Err(e) => Err(e),
        }
    }

    /// Returns `true` if a block with `hash` has been accepted.
    pub fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusError> {
        Ok(self.headers.has(*hash)?)
    }

    /// Returns the header for `hash` if stored.
    pub fn get_header(&self, hash: Hash) -> Result<Option<Header>, ConsensusError> {
        Ok(self.headers.get_header(hash)?)
    }

    /// Returns the full block for `hash` if both header and transactions are stored.
    pub fn get_block(&self, hash: Hash) -> Result<Option<Block>, ConsensusError> {
        let Some(header) = self.headers.get_header(hash)? else {
            return Ok(None);
        };
        let txs = self.block_txs.get(hash)?.unwrap_or_default();
        Ok(Some(Block::new(header, txs)))
    }

    /// Returns the current BlockDAG tips.
    pub fn get_tips(&self) -> Result<Vec<Hash>, ConsensusError> {
        Ok(self.tips.get()?)
    }

    /// Returns the current virtual state.
    pub fn get_virtual_state(&self) -> Result<Option<VirtualState>, ConsensusError> {
        Ok(self.virtual_state.get()?)
    }

    /// Returns the block status for `hash`, if any.
    pub fn get_block_status(&self, hash: Hash) -> Result<Option<BlockStatus>, ConsensusError> {
        Ok(self.statuses.get(hash)?)
    }

    /// Returns the per-block [`jio_consensus_core::utxo::utxo_diff::UtxoDiff`] for `hash`, if any.
    pub fn get_utxo_diff(
        &self,
        hash: Hash,
    ) -> Result<Option<jio_consensus_core::utxo::utxo_diff::UtxoDiff>, ConsensusError> {
        Ok(self.utxo_diffs.get(hash)?)
    }

    /// Returns direct child hashes for `hash`.
    pub fn get_children(&self, hash: Hash) -> Result<Vec<Hash>, ConsensusError> {
        Ok(self.relations.get_children(hash)?)
    }

    /// Returns the block subsidy in sompi at `daa_score`.
    pub fn calc_block_subsidy(&self, daa_score: u64) -> u64 {
        calc_block_subsidy(&self.params, daa_score)
    }

    /// Returns the PoW work value for compact difficulty `bits`.
    pub fn calc_block_work(&self, bits: u32) -> jio_consensus_core::BlueWorkType {
        crate::processes::difficulty::calc_work(bits)
    }

    /// Returns the underlying key-value store handle.
    pub fn raw_store(&self) -> &Arc<S> {
        &self.store
    }
}

fn preflight_quhash_diff(qh: &QuHash, diff: &UtxoDiff) -> Result<(), QuHashError> {
    let mut removed = HashSet::with_capacity(diff.remove.len());
    for (outpoint, entry) in &diff.remove {
        let digest = calc_utxo_entry_digest(outpoint, entry);
        if !qh.contains_digest(&digest) {
            return Err(QuHashError::MissingElement(digest));
        }
        removed.insert(digest);
    }
    for (outpoint, entry) in &diff.add {
        let digest = calc_utxo_entry_digest(outpoint, entry);
        if qh.contains_digest(&digest) && !removed.contains(&digest) {
            return Err(QuHashError::DuplicateElement(digest));
        }
    }
    Ok(())
}

fn to_core_error(err: ConsensusError) -> ConsensusCoreError {
    match err {
        ConsensusError::Core(core_err) => core_err,
        _ => ConsensusCoreError::MissingParents,
    }
}

impl<S: KeyValueStore + 'static> jio_consensus_core::api::ConsensusApi for ConsensusEngine<S> {
    fn validate_and_insert_block(&self, block: &Block) -> Result<Hash, ConsensusCoreError> {
        self.submit_block(block).map_err(to_core_error)
    }

    fn validate_header(&self, header: &Header) -> Result<(), ConsensusCoreError> {
        ConsensusEngine::validate_header(self, header).map_err(to_core_error)
    }

    fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusCoreError> {
        ConsensusEngine::has_block(self, hash).map_err(to_core_error)
    }

    fn get_stats(&self) -> Result<jio_consensus_core::api::ConsensusStats, ConsensusCoreError> {
        let vs = self.get_virtual_state().map_err(to_core_error)?.unwrap_or_default();
        let tips = self.dag_tips().map_err(to_core_error)?;
        let snap = self.pipeline_monitor.snapshot();
        Ok(jio_consensus_core::api::ConsensusStats {
            block_counts: jio_consensus_core::api::BlockCount::new(
                snap.virtual_blocks_processed,
                snap.headers_processed,
            ),
            num_tips: tips.len() as u64,
            virtual_stats: jio_consensus_core::api::VirtualStateStats {
                num_parents: vs.parents.len() as u32,
                daa_score: vs.daa_score,
                bits: vs.bits,
                past_median_time: vs.past_median_time,
            },
        })
    }

    fn estimate_block_count(&self) -> Result<jio_consensus_core::api::BlockCount, ConsensusCoreError> {
        let snap = self.pipeline_monitor.snapshot();
        Ok(jio_consensus_core::api::BlockCount::new(
            snap.virtual_blocks_processed,
            snap.headers_processed,
        ))
    }

    fn validate_mempool_transaction(
        &self,
        tx: &jio_consensus_core::tx::Transaction,
    ) -> Result<(u64, u64), ConsensusCoreError> {
        ConsensusEngine::validate_mempool_tx(self, tx).map_err(to_core_error)
    }

    fn get_virtual_daa_score(&self) -> Result<u64, ConsensusCoreError> {
        Ok(self
            .get_virtual_state()
            .map_err(to_core_error)?
            .map_or(0, |vs| vs.daa_score))
    }

    fn get_virtual_bits(&self) -> Result<u32, ConsensusCoreError> {
        Ok(self
            .get_virtual_state()
            .map_err(to_core_error)?
            .map_or(self.params.genesis.bits, |vs| vs.bits))
    }

    fn get_virtual_past_median_time(&self) -> Result<u64, ConsensusCoreError> {
        Ok(self
            .get_virtual_state()
            .map_err(to_core_error)?
            .map_or(self.params.genesis.timestamp, |vs| vs.past_median_time))
    }

    fn get_sink(&self) -> Result<Hash, ConsensusCoreError> {
        Ok(self
            .get_virtual_state()
            .map_err(to_core_error)?
            .map_or(self.params.genesis.hash, |vs| vs.ghostdag_data.selected_parent))
    }

    fn get_sink_timestamp(&self) -> Result<u64, ConsensusCoreError> {
        let sink = self.get_sink()?;
        Ok(ConsensusEngine::get_header(self, sink)
            .map_err(to_core_error)?
            .map_or(self.params.genesis.timestamp, |h| h.timestamp))
    }

    fn get_tips(&self) -> Result<Vec<Hash>, ConsensusCoreError> {
        self.dag_tips().map_err(to_core_error)
    }

    fn get_header(&self, hash: Hash) -> Result<Option<Arc<Header>>, ConsensusCoreError> {
        Ok(ConsensusEngine::get_header(self, hash)
            .map_err(to_core_error)?
            .map(Arc::new))
    }

    fn get_block(&self, hash: Hash) -> Result<Option<Block>, ConsensusCoreError> {
        ConsensusEngine::get_block(self, hash).map_err(to_core_error)
    }

    fn get_block_parents(&self, hash: Hash) -> Result<Option<Arc<Vec<Hash>>>, ConsensusCoreError> {
        if !self.headers.has(hash).map_err(|e| to_core_error(e.into()))? {
            return Ok(None);
        }
        let parents = self
            .relations
            .get_parents(hash)
            .map_err(|e| to_core_error(e.into()))?;
        Ok(Some(Arc::new(parents)))
    }

    fn get_block_children(&self, hash: Hash) -> Result<Option<Vec<Hash>>, ConsensusCoreError> {
        if !self.headers.has(hash).map_err(|e| to_core_error(e.into()))? {
            return Ok(None);
        }
        let children = self
            .relations
            .get_children(hash)
            .map_err(|e| to_core_error(e.into()))?;
        Ok(Some(children))
    }

    fn get_block_status(&self, hash: Hash) -> Result<Option<BlockStatus>, ConsensusCoreError> {
        self.statuses.get(hash).map_err(|e| to_core_error(e.into()))
    }

    fn get_block_acceptance_data(
        &self,
        hash: Hash,
    ) -> Result<Option<Arc<jio_consensus_core::acceptance_data::AcceptanceData>>, ConsensusCoreError>
    {
        Ok(self
            .storage
            .acceptance_data
            .get(hash)
            .map_err(|e| to_core_error(e.into()))?
            .map(Arc::new))
    }

    fn is_chain_ancestor_of(&self, low: Hash, high: Hash) -> Result<bool, ConsensusCoreError> {
        crate::processes::reachability::inquirer::ReachabilityInquirer::new(&self.reachability)
            .is_chain_ancestor_of(low, high)
            .map_err(|e| to_core_error(e.into()))
    }

    fn pruning_point(&self) -> Hash {
        self.params.genesis.hash
    }

    fn creation_timestamp(&self) -> u64 {
        self.params.genesis.timestamp
    }
}

impl<S: KeyValueStore> Service for ConsensusEngine<S> {
    fn name(&self) -> &'static str {
        "consensus"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        self.running = true;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        self.running = false;
        Ok(())
    }
}

/// Helper to extract transactions owned for mergeset resolution tests.
#[allow(dead_code)]
fn _tx_slice(txs: &[Transaction]) -> &[Transaction] {
    txs
}
