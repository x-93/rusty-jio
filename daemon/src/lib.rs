//! Full-node daemon orchestrator (`JiopadNode`) and CPU miner (`cpu_miner`).

pub mod cpu_miner;

use std::sync::{Arc, RwLock};

use jio_addressmanager::AddressManager;
use jio_connectionmanager::{ConnectionConfig, ConnectionManager};
use jio_consensus::consensus::ConsensusEngine;
use jio_consensus_core::config::params::NetworkParams;
use jio_consensus_core::network::NetworkId;
use jio_consensusmanager::ConsensusManager;
use jio_database::{KeyValueStore, MemoryStore};
use jio_hashes::Hash;
use jio_mining::mempool::Mempool;
use jio_notify::notifier::NotificationHub;
use jio_perf_monitor::PerfCounters;
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::GetBlockTemplateRequest;
use jio_rpc_service::RpcCoreService;
use jio_utxoindex::UtxoIndex;
use thiserror::Error;

use crate::cpu_miner::mine_block;

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("consensus error: {0}")]
    Consensus(#[from] jio_consensus::errors::ConsensusError),
    #[error("database error: {0}")]
    Database(#[from] jio_database::DbError),
    #[error("rpc error: {0}")]
    Rpc(#[from] jio_rpc_core::RpcError),
    #[error("miner error: {0}")]
    Miner(#[from] crate::cpu_miner::MinerError),
}

#[derive(Clone, Debug)]
pub struct NodeConfig {
    pub network: NetworkId,
    pub enable_utxo_index: bool,
    pub p2p_id: String,
    pub max_block_mass: u64,
    pub min_fee_per_gram: u64,
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            network: NetworkId::new(jio_consensus_core::network::NetworkType::Devnet),
            enable_utxo_index: true,
            p2p_id: "jiopad-node".to_string(),
            max_block_mass: 500_000,
            min_fee_per_gram: 1,
        }
    }
}

/// Embedded full-node runtime combining consensus, mempool, UTXO index, peer managers, and RPC.
pub struct JiopadNode<S: KeyValueStore> {
    pub consensus_manager: Arc<ConsensusManager<S>>,
    pub mempool: Arc<RwLock<Mempool>>,
    pub utxo_index: Option<Arc<UtxoIndex<S>>>,
    pub address_manager: Arc<AddressManager<S>>,
    pub connection_manager: Arc<ConnectionManager<S>>,
    pub notifier: Arc<NotificationHub>,
    pub perf: Arc<PerfCounters>,
    pub rpc: Arc<RpcCoreService<S>>,
}

impl JiopadNode<MemoryStore> {
    pub fn new_in_memory(config: NodeConfig) -> Result<Self, DaemonError> {
        Self::with_stores(config, MemoryStore::default(), MemoryStore::default())
    }
}

impl<S: KeyValueStore> JiopadNode<S> {
    pub fn with_stores(
        config: NodeConfig,
        consensus_store: S,
        aux_store: S,
    ) -> Result<Self, DaemonError> {
        let shared_store = Arc::new(aux_store);
        let params = NetworkParams::from_network(config.network);
        let engine = Arc::new(ConsensusEngine::new(params, consensus_store)?);
        let notifier = Arc::new(NotificationHub::new());
        let consensus_manager = Arc::new(ConsensusManager::new(
            engine,
            None,
            Some(Arc::clone(&notifier)),
        ));
        let mempool = Arc::new(RwLock::new(Mempool::new(
            config.max_block_mass,
            config.min_fee_per_gram,
        )));
        let utxo_index = if config.enable_utxo_index {
            Some(Arc::new(UtxoIndex::new(Arc::clone(&shared_store))?))
        } else {
            None
        };
        let address_manager = Arc::new(AddressManager::new(shared_store, 1_024));
        let connection_manager = Arc::new(ConnectionManager::new(
            ConnectionConfig::default(),
            Arc::clone(&address_manager),
        ));
        let rpc = Arc::new(RpcCoreService::new(
            config.p2p_id,
            Arc::clone(&consensus_manager),
            Arc::clone(&mempool),
            utxo_index.clone(),
            Arc::clone(&connection_manager),
            Some(Arc::clone(&notifier)),
        ));
        let perf = Arc::new(PerfCounters::new());
        Ok(Self {
            consensus_manager: Arc::clone(&consensus_manager),
            mempool,
            utxo_index,
            address_manager,
            connection_manager,
            notifier,
            perf,
            rpc,
        })
    }

    /// Requests a block template, solves PoW on CPU, and submits it to consensus.
    pub fn mine_one_block(
        &self,
        pay_address: &str,
        max_iters: u64,
    ) -> Result<Option<Hash>, DaemonError> {
        let tmpl = self.rpc.get_block_template(GetBlockTemplateRequest {
            pay_address: pay_address.to_string(),
            extra_data: b"jiopad-cpu-miner".to_vec(),
        })?;
        let mut block = tmpl.block;
        let epoch_seed = self.consensus_manager.params().genesis.hash;
        if mine_block(&mut block, epoch_seed, 0, max_iters)? {
            let hash = self.consensus_manager.submit_block(&block)?;
            self.perf.inc_blocks();
            Ok(Some(hash))
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_addresses::{Address, Prefix};

    #[test]
    fn jiopad_node_boots_and_mines_genesis_child_on_devnet() {
        let node = JiopadNode::new_in_memory(NodeConfig::default()).unwrap();
        let addr = Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"miner-pubkey").encode();
        let mined = node.mine_one_block(&addr, 50_000).unwrap();
        assert!(mined.is_some());
        let dag = node.rpc.get_block_dag_info().unwrap();
        assert_eq!(dag.tip_hashes, vec![mined.unwrap()]);
    }
}
