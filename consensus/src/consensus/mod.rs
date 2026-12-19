//! Consensus engine implementation and lifecycle management.

pub mod cache_policy_builder;
pub mod ctl;
pub mod factory;
pub mod services;
pub mod storage;
#[cfg(test)]
pub mod test_consensus;
pub mod utxo_set_override;

use std::collections::VecDeque;
use std::sync::{Arc, RwLock};

use jio_consensus_core::{
    BlockHashSet, HashMapCustomHasher,
    acceptance_data::AcceptanceData,
    block::Block,
    blockstatus::BlockStatus,
    config::params::NetworkParams,
    constants::BLOCK_VERSION,
    errors::block::BlockError,
    errors::consensus::ConsensusCoreError,
    header::Header,
    quhash::{QuHash, UtxoQuHashExtensions},
    tx::Transaction,
};
use jio_consensus_notify::notification::Notification;
use jio_core::{CoreError, Service};
use jio_database::cache::CachePolicy;
use jio_database::{DbError, KeyValueStore};
use jio_hashes::Hash;
use jio_math::Uint192;
use jio_pow::{EpochScratchpad, State as PowState};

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
use crate::pipeline::virtual_processor::utxo_validation::resolve_mergeset_utxos;
use crate::processes::dagknight::DagKnightManager;
use crate::processes::ghostdag::protocol::GhostdagManager;
use crate::processes::reachability::inquirer::ReachabilityInquirer;
use crate::processes::reachability::tree::ReachabilityTree;
use crate::processes::transaction_validator::tx_validation_in_isolation::validate_tx_in_isolation;

/// Maximum number of 4 MiB PoW epoch scratchpads retained in RAM (16 MiB cap).
const MAX_CACHED_EPOCHS: usize = 4;

/// Stateful consensus engine backed by a [`KeyValueStore`].
#[derive(Debug)]
pub struct ConsensusEngine<S: KeyValueStore> {
    params: NetworkParams,
    store: Arc<S>,
    headers: DbHeadersStore<S>,
    statuses: DbStatusesStore<S>,
    relations: DbRelationsStore<S>,
    reachability: DbReachabilityStore<S>,
    ghostdag: DbGhostdagStore<S>,
    tips: DbTipsStore<S>,
    block_txs: DbBlockTransactionsStore<S>,
    acceptance_data: DbAcceptanceDataStore<S>,
    utxo_diffs: DbUtxoDiffsStore<S>,
    utxo_commitments: DbUtxoMultisetsStore<S>,
    utxo_set: DbUtxoSetStore<S>,
    virtual_state: DbVirtualStateStore<S>,
    quhash: RwLock<QuHash>,
    epoch_cache: RwLock<VecDeque<(Hash, Arc<EpochScratchpad>)>>,
    running: bool,
}

impl<S: KeyValueStore> ConsensusEngine<S> {
    /// Creates a new [`ConsensusEngine`] and initializes the genesis DAG state.
    pub fn new(params: NetworkParams, store: S) -> Result<Self, ConsensusError> {
        params.validate().map_err(ConsensusCoreError::from)?;
        let store = Arc::new(store);
        let policy = CachePolicy::default();

        let headers = DbHeadersStore::new(Arc::clone(&store), policy);
        let statuses = DbStatusesStore::new(Arc::clone(&store), policy);
        let relations = DbRelationsStore::new(Arc::clone(&store), policy);
        let reachability = DbReachabilityStore::new(Arc::clone(&store), policy);
        let ghostdag = DbGhostdagStore::new(Arc::clone(&store), policy);
        let tips = DbTipsStore::new(Arc::clone(&store));
        let block_txs = DbBlockTransactionsStore::new(Arc::clone(&store), policy);
        let acceptance_data = DbAcceptanceDataStore::new(Arc::clone(&store), policy);
        let utxo_diffs = DbUtxoDiffsStore::new(Arc::clone(&store), policy);
        let utxo_commitments = DbUtxoMultisetsStore::new(Arc::clone(&store), policy);
        let utxo_set = DbUtxoSetStore::new(Arc::clone(&store));
        let virtual_state = DbVirtualStateStore::new(Arc::clone(&store));

        let genesis_block = params.genesis.to_block();
        let genesis_gd = GhostdagManager::<S>::genesis_data();
        let quhash = QuHash::new();
        let genesis_utxo_commitment = quhash.finalize();

        headers.insert(&genesis_block.header)?;
        statuses.set(params.genesis_hash, BlockStatus::StatusUTXOValid)?;
        relations.insert(params.genesis_hash, &[])?;
        ReachabilityTree::new(&reachability).init_origin(params.genesis_hash)?;
        ghostdag.insert(params.genesis_hash, &genesis_gd)?;
        tips.set(&[params.genesis_hash])?;
        block_txs.insert(params.genesis_hash, &genesis_block.transactions)?;
        utxo_commitments.insert(params.genesis_hash, genesis_utxo_commitment)?;
        virtual_state.set(&VirtualState {
            parents: vec![params.genesis_hash],
            daa_score: genesis_block.header.daa_score,
            bits: genesis_block.header.bits,
            past_median_time: genesis_block.header.timestamp,
            ghostdag_data: genesis_gd,
            utxo_commitment: genesis_utxo_commitment,
        })?;

        Ok(Self {
            params,
            store,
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
            running: false,
        })
    }

    /// Returns the active [`NetworkParams`].
    pub const fn params(&self) -> &NetworkParams {
        &self.params
    }

    /// Returns the active PoW epoch seed (anchored at genesis until DAA epoch rotation).
    pub const fn epoch_seed(&self) -> Hash {
        self.params.genesis_hash
    }

    /// Returns current unreferenced DAG tip hashes.
    pub fn dag_tips(&self) -> Result<Vec<Hash>, ConsensusError> {
        Ok(self.tips.get()?)
    }

    /// Returns stored [`GhostdagData`] (including `dagknight_k`) for `hash`.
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
    pub const fn utxo_set(&self) -> &DbUtxoSetStore<S> {
        &self.utxo_set
    }

    /// Returns a [`ReachabilityInquirer`] over the consensus reachability store.
    pub const fn reachability_inquirer(&self) -> ReachabilityInquirer<'_, S> {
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
        if let Some(pos) = guard.iter().position(|(seed, _)| *seed == epoch_seed) {
            let entry = guard.remove(pos).expect("index verified");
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
        let mut seen = BlockHashSet::with_capacity(parents.len());
        for parent in parents {
            if !seen.insert(*parent) {
                return Err(ConsensusCoreError::from(BlockError::DuplicateParent(*parent)).into());
            }
            if !self.headers.has(*parent)? {
                return Err(ConsensusError::MissingParent(*parent));
            }
        }
        let scratchpad = self.epoch_scratchpad(self.epoch_seed())?;
        let (passed, _) = PowState::with_epoch(header, scratchpad)?.check_pow(header.nonce);
        if !passed {
            return Err(ConsensusError::InvalidPow);
        }
        Ok(())
    }

    /// Validates and records a [`Block`] in the BlockDAG (Reachability, DAGKNIGHT ordering,
    /// UTXO mergeset resolution, `AcceptanceData`, and `QuHash` UTXO commitment).
    pub fn submit_block(&self, block: &Block) -> Result<Hash, ConsensusError> {
        let hash = jio_consensus_core::hashing::header::hash(&block.header);
        if self.headers.has(hash)? {
            return Err(ConsensusError::DuplicateBlock(hash));
        }
        self.validate_header(&block.header)?;
        if !block.verify_merkle_root() {
            return Err(ConsensusCoreError::from(BlockError::InvalidMerkleRoot).into());
        }
        for tx in &block.transactions {
            if let Err(_err) = validate_tx_in_isolation(tx) {
                return Err(ConsensusCoreError::from(
                    jio_consensus_core::errors::tx::TxError::NoInputs,
                )
                .into());
            }
        }

        let parents = block.header.direct_parents();
        let (_, dk_data) =
            DagKnightManager::new(&self.relations, &self.reachability, &self.ghostdag)
                .order_block(parents, self.params.ghostdag_k, Uint192::ONE)?;

        let resolution = resolve_mergeset_utxos(
            &self.utxo_set,
            &[(hash, &block.transactions)],
            block.header.daa_score,
            block.header.timestamp,
            self.params.coinbase_maturity,
        )?;

        let new_commitment = {
            let mut qh = self.quhash.write().map_err(|_| DbError::LockPoisoned)?;
            qh.apply_utxo_diff(&resolution.utxo_diff)?;
            qh.finalize()
        };

        self.utxo_set.apply_diff(&resolution.utxo_diff)?;
        self.utxo_diffs.insert(hash, &resolution.utxo_diff)?;
        self.acceptance_data
            .insert(hash, &resolution.acceptance_data)?;
        self.utxo_commitments.insert(hash, new_commitment)?;

        self.headers.insert(&block.header)?;
        self.block_txs.insert(hash, &block.transactions)?;
        self.relations.insert(hash, parents)?;
        ReachabilityTree::new(&self.reachability).add_dag_block(
            hash,
            dk_data.selected_parent,
            parents,
        )?;
        self.ghostdag.insert(hash, &dk_data)?;
        let current_tips = self.tips.add_tip(hash, parents)?;
        self.statuses.set(hash, BlockStatus::StatusUTXOValid)?;

        self.virtual_state.set(&VirtualState {
            parents: current_tips,
            daa_score: block.header.daa_score,
            bits: block.header.bits,
            past_median_time: block.header.timestamp,
            ghostdag_data: dk_data,
            utxo_commitment: new_commitment,
        })?;

        let _note = Notification::BlockAdded { hash };
        Ok(hash)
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

    /// Returns the underlying key-value store handle.
    pub fn raw_store(&self) -> &Arc<S> {
        &self.store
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
