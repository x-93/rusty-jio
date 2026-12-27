//! Consensus internal service registry.

use std::fmt;
use std::sync::Arc;

use jio_consensus_core::config::params::Params;
use jio_consensus_core::network::{NetworkId, NetworkType};
use jio_database::db::KeyValueStore;

use crate::consensus::storage::ConsensusStorage;
use crate::model::services::reachability::DbReachabilityService;
use crate::model::services::relations::RelationsService;
use crate::model::services::statuses::StatusesService;
use crate::model::stores::ghostdag::DbGhostdagStore;
use crate::model::stores::headers::DbHeadersStore;
use crate::model::stores::relations::DbRelationsStore;
use crate::processes::coinbase::{
    CoinbaseManager, DEFAULT_MAX_COINBASE_PAYLOAD_LEN, DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
};
use crate::processes::ghostdag::protocol::GhostdagManager;

/// Primary GHOSTDAG manager wired to `rusty-jio` persistent stores.
pub type DbGhostdagManager<S> = GhostdagManager<
    DbGhostdagStore<S>,
    Arc<DbRelationsStore<S>>,
    DbReachabilityService<S>,
    DbHeadersStore<S>,
>;

/// Bundled consensus services shared across pipeline stages.
pub struct ConsensusServices<S: KeyValueStore> {
    pub reachability: DbReachabilityService<S>,
    pub relations: RelationsService<S>,
    pub statuses: StatusesService<S>,
    pub ghostdag_primary_manager: Arc<DbGhostdagManager<S>>,
    pub coinbase_manager: CoinbaseManager,
}

impl<S: KeyValueStore> Clone for ConsensusServices<S> {
    fn clone(&self) -> Self {
        Self {
            reachability: self.reachability.clone(),
            relations: self.relations.clone(),
            statuses: self.statuses.clone(),
            ghostdag_primary_manager: Arc::clone(&self.ghostdag_primary_manager),
            coinbase_manager: self.coinbase_manager.clone(),
        }
    }
}

impl<S: KeyValueStore> fmt::Debug for ConsensusServices<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConsensusServices").finish_non_exhaustive()
    }
}

impl<S: KeyValueStore> ConsensusServices<S> {
    /// Builds [`ConsensusServices`] backed by `storage` with default devnet parameters.
    pub fn new(storage: &ConsensusStorage<S>) -> Self {
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        Self::with_params(storage, &params)
    }

    /// Builds [`ConsensusServices`] backed by `storage` and `params`.
    pub fn with_params(storage: &ConsensusStorage<S>, params: &Params) -> Self {
        let reachability = DbReachabilityService::new(Arc::clone(&storage.reachability));
        let relations = RelationsService::new(Arc::clone(&storage.relations));
        let statuses = StatusesService::new(Arc::clone(&storage.statuses));
        let ghostdag_primary_manager = Arc::new(GhostdagManager::new(
            params.genesis.hash,
            params.ghostdag_k,
            Arc::clone(&storage.ghostdag),
            Arc::clone(&storage.relations),
            Arc::clone(&storage.headers),
            reachability.clone(),
        ));
        let coinbase_manager = CoinbaseManager::new(
            DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
            DEFAULT_MAX_COINBASE_PAYLOAD_LEN,
            params.deflationary_phase_daa_score,
            params.pre_deflationary_phase_base_subsidy,
            params.target_time_per_block,
        );
        Self {
            reachability,
            relations,
            statuses,
            ghostdag_primary_manager,
            coinbase_manager,
        }
    }
}
