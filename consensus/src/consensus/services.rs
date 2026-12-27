//! Consensus internal service registry.

use std::fmt;
use std::sync::Arc;

use jio_consensus_core::KType;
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
    pub network: NetworkId,
    pub ghostdag_k: KType,
    pub target_time_per_block: u64,
    pub reachability: DbReachabilityService<S>,
    pub relations: RelationsService<S>,
    pub statuses: StatusesService<S>,
    pub ghostdag_primary_manager: Arc<DbGhostdagManager<S>>,
    pub coinbase_manager: CoinbaseManager,
}

impl<S: KeyValueStore> Clone for ConsensusServices<S> {
    fn clone(&self) -> Self {
        Self {
            network: self.network,
            ghostdag_k: self.ghostdag_k,
            target_time_per_block: self.target_time_per_block,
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
        f.debug_struct("ConsensusServices")
            .field("network", &self.network)
            .field("ghostdag_k", &self.ghostdag_k)
            .field("target_time_per_block", &self.target_time_per_block)
            .finish_non_exhaustive()
    }
}

impl<S: KeyValueStore> ConsensusServices<S> {
    /// Builds [`ConsensusServices`] backed by `storage` with default devnet parameters.
    ///
    /// Prefer [`Self::with_params`] for non-devnet networks.
    pub fn new(storage: &ConsensusStorage<S>) -> Self {
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        Self::with_params(storage, &params)
    }

    /// Builds [`ConsensusServices`] backed by `storage` and explicit network `params`.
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
            network: params.net,
            ghostdag_k: params.ghostdag_k,
            target_time_per_block: params.target_time_per_block,
            reachability,
            relations,
            statuses,
            ghostdag_primary_manager,
            coinbase_manager,
        }
    }
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::config::params::{MAINNET_PARAMS, TESTNET11_PARAMS};
    use jio_consensus_core::errors::consensus::ConsensusCoreError;
    use jio_consensus_core::quhash::QuHashError;
    use jio_database::{DbError, MemoryStore};
    use jio_hashes::Hash;

    use super::*;
    use crate::consensus::cache_policy_builder::CachePolicyBuilder;
    use crate::consensus::{ConsensusEngine, to_core_error};
    use crate::errors::ConsensusError;
    use crate::pipeline::virtual_processor::errors::VirtualProcessorError;

    #[test]
    fn consensus_services_with_params_respects_mainnet_and_testnet11() {
        let store = Arc::new(MemoryStore::new());
        let storage = ConsensusStorage::new(store, &CachePolicyBuilder::default());

        let mainnet_svc = ConsensusServices::with_params(&storage, &MAINNET_PARAMS);
        assert_eq!(mainnet_svc.network, NetworkId::MAINNET);
        assert_eq!(mainnet_svc.ghostdag_k, MAINNET_PARAMS.ghostdag_k);
        assert_eq!(
            mainnet_svc.target_time_per_block,
            MAINNET_PARAMS.target_time_per_block
        );
        assert_eq!(
            mainnet_svc.coinbase_manager.calc_block_subsidy(1),
            MAINNET_PARAMS.pre_deflationary_phase_base_subsidy
        );

        let tn11_svc = ConsensusServices::with_params(&storage, &TESTNET11_PARAMS);
        assert_eq!(tn11_svc.network, TESTNET11_PARAMS.net);
        assert_eq!(tn11_svc.ghostdag_k, 124);
        assert_eq!(tn11_svc.target_time_per_block, 100);
        assert_eq!(
            tn11_svc.coinbase_manager.calc_block_subsidy(1),
            TESTNET11_PARAMS.pre_deflationary_phase_base_subsidy
        );

        let engine = ConsensusEngine::new(TESTNET11_PARAMS, MemoryStore::new()).expect("engine");
        assert_eq!(engine.services().ghostdag_k, 124);
        assert_eq!(engine.services().target_time_per_block, 100);
    }

    #[test]
    fn to_core_error_preserves_distinct_error_variants() {
        let h = Hash::from_u64_word(42);
        assert_eq!(
            to_core_error(ConsensusError::InvalidPow),
            ConsensusCoreError::InvalidPow
        );
        assert_eq!(
            to_core_error(ConsensusError::DuplicateBlock(h)),
            ConsensusCoreError::DuplicateBlock(h)
        );
        assert_eq!(
            to_core_error(ConsensusError::MissingParent(h)),
            ConsensusCoreError::MissingParent(h)
        );
        assert!(matches!(
            to_core_error(ConsensusError::Database(DbError::KeyNotFound)),
            ConsensusCoreError::Database(_)
        ));
        assert!(matches!(
            to_core_error(ConsensusError::Virtual(
                VirtualProcessorError::InvalidVirtualParents
            )),
            ConsensusCoreError::Virtual(_)
        ));
        assert_eq!(
            to_core_error(ConsensusError::QuHash(QuHashError::MissingElement(h))),
            ConsensusCoreError::QuHash(QuHashError::MissingElement(h))
        );
    }
}
