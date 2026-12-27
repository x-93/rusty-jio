//! Consensus storage wiring.

use std::sync::Arc;

use jio_database::db::KeyValueStore;

use crate::consensus::cache_policy_builder::CachePolicyBuilder;
use crate::model::stores::acceptance_data::DbAcceptanceDataStore;
use crate::model::stores::block_transactions::DbBlockTransactionsStore;
use crate::model::stores::ghostdag::DbGhostdagStore;
use crate::model::stores::headers::DbHeadersStore;
use crate::model::stores::past_pruning_points::DbPastPruningPointsStore;
use crate::model::stores::pruning::DbPruningStore;
use crate::model::stores::pruning_utxoset::DbPruningUtxosetStore;
use crate::model::stores::reachability::DbReachabilityStore;
use crate::model::stores::relations::DbRelationsStore;
use crate::model::stores::statuses::DbStatusesStore;
use crate::model::stores::tips::DbTipsStore;
use crate::model::stores::utxo_diffs::DbUtxoDiffsStore;
use crate::model::stores::utxo_multisets::DbUtxoMultisetsStore;
use crate::model::stores::utxo_set::DbUtxoSetStore;
use crate::model::stores::virtual_state::DbVirtualStateStore;

/// Unified storage bundle owning all consensus database stores.
#[derive(Debug, Clone)]
pub struct ConsensusStorage<S: KeyValueStore> {
    pub store: Arc<S>,
    pub headers: Arc<DbHeadersStore<S>>,
    pub statuses: Arc<DbStatusesStore<S>>,
    pub relations: Arc<DbRelationsStore<S>>,
    pub reachability: Arc<DbReachabilityStore<S>>,
    pub ghostdag: Arc<DbGhostdagStore<S>>,
    pub tips: Arc<DbTipsStore<S>>,
    pub block_txs: Arc<DbBlockTransactionsStore<S>>,
    pub acceptance_data: Arc<DbAcceptanceDataStore<S>>,
    pub utxo_diffs: Arc<DbUtxoDiffsStore<S>>,
    pub utxo_commitments: Arc<DbUtxoMultisetsStore<S>>,
    pub utxo_set: Arc<DbUtxoSetStore<S>>,
    pub virtual_state: Arc<DbVirtualStateStore<S>>,
    pub pruning: Arc<DbPruningStore<S>>,
    pub past_pruning_points: Arc<DbPastPruningPointsStore<S>>,
    pub pruning_utxoset: Arc<DbPruningUtxosetStore<S>>,
}

impl<S: KeyValueStore> ConsensusStorage<S> {
    /// Initializes all consensus stores over `store` using `cache` policies.
    pub fn new(store: Arc<S>, cache: &CachePolicyBuilder) -> Self {
        Self {
            headers: Arc::new(DbHeadersStore::new(Arc::clone(&store), cache.headers)),
            statuses: Arc::new(DbStatusesStore::new(Arc::clone(&store), cache.statuses)),
            relations: Arc::new(DbRelationsStore::new(Arc::clone(&store), cache.relations)),
            reachability: Arc::new(DbReachabilityStore::new(
                Arc::clone(&store),
                cache.reachability,
            )),
            ghostdag: Arc::new(DbGhostdagStore::new(Arc::clone(&store), cache.ghostdag)),
            tips: Arc::new(DbTipsStore::new(Arc::clone(&store))),
            block_txs: Arc::new(DbBlockTransactionsStore::new(
                Arc::clone(&store),
                cache.block_txs,
            )),
            acceptance_data: Arc::new(DbAcceptanceDataStore::new(
                Arc::clone(&store),
                cache.acceptance_data,
            )),
            utxo_diffs: Arc::new(DbUtxoDiffsStore::new(Arc::clone(&store), cache.utxo_diffs)),
            utxo_commitments: Arc::new(DbUtxoMultisetsStore::new(
                Arc::clone(&store),
                cache.utxo_commitments,
            )),
            utxo_set: Arc::new(DbUtxoSetStore::new(Arc::clone(&store))),
            virtual_state: Arc::new(DbVirtualStateStore::new(Arc::clone(&store))),
            pruning: Arc::new(DbPruningStore::new(Arc::clone(&store))),
            past_pruning_points: Arc::new(DbPastPruningPointsStore::new(
                Arc::clone(&store),
                cache.headers,
            )),
            pruning_utxoset: Arc::new(DbPruningUtxosetStore::new(Arc::clone(&store))),
            store,
        }
    }
}
