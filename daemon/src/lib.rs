//! Full-node daemon orchestrator (`JiopadNode`) and CPU miner (`cpu_miner`).

pub mod cpu_miner;

use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::Duration;

const P2P_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const P2P_IO_TIMEOUT: Duration = Duration::from_secs(30);

use jio_addressmanager::AddressManager;
use jio_connectionmanager::{ConnectionConfig, ConnectionManager};
use jio_consensus::consensus::ConsensusEngine;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::network::NetworkId;
use jio_consensusmanager::ConsensusManager;
use jio_core::time::unix_now;
use jio_database::{DiskStore, KeyValueStore, MemoryStore};
use jio_hashes::Hash;
use jio_index_processor::IndexProcessor;
use jio_mining::mempool::Mempool;
use jio_notify::notifier::NotificationHub;
use jio_p2p::common::ProtocolVersion;
use jio_p2p::core::hub::Hub;
use jio_p2p::core::peer::Peer;
use jio_p2p::core::{VersionMessage, read_frame, write_frame};
use jio_p2p::handshake::{perform_initiator_handshake, perform_responder_handshake};
use jio_perf_monitor::PerfCounters;
use jio_protocol_flows::flow_context::FlowContext;
use jio_protocol_flows::flow_trait::Flow;
use jio_protocol_flows::v6::V6FlowRouter;
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::GetBlockTemplateRequest;
use jio_rpc_service::RpcCoreService;
use jio_tower::counters::TowerCounters;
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
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("p2p error: {0}")]
    P2p(#[from] jio_p2p::common::P2pError),
    #[error("connection manager error: {0}")]
    ConnectionManager(#[from] jio_connectionmanager::ConnectionManagerError),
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

/// Embedded full-node runtime combining consensus, mempool, UTXO index, peer managers, P2P flows, and RPC.
pub struct JiopadNode<S: KeyValueStore> {
    pub consensus_manager: Arc<ConsensusManager<S>>,
    pub index_processor: Option<Arc<IndexProcessor<S>>>,
    pub mempool: Arc<RwLock<Mempool>>,
    pub utxo_index: Option<Arc<UtxoIndex<S>>>,
    pub address_manager: Arc<AddressManager<S>>,
    pub connection_manager: Arc<ConnectionManager<S>>,
    pub notifier: Arc<NotificationHub>,
    pub hub: Arc<Hub>,
    pub flow_context: Arc<FlowContext<S>>,
    pub perf: Arc<PerfCounters>,
    pub rpc_counters: Arc<TowerCounters>,
    pub rpc: Arc<RpcCoreService<S>>,
}

impl JiopadNode<MemoryStore> {
    pub fn new_in_memory(config: NodeConfig) -> Result<Self, DaemonError> {
        Self::with_stores(config, MemoryStore::default(), MemoryStore::default())
    }
}

impl JiopadNode<DiskStore> {
    /// Opens a persistent disk-backed [`JiopadNode`] under `dir` (`consensus/` and `meta/`).
    pub fn open_disk(config: NodeConfig, dir: impl AsRef<Path>) -> Result<Self, DaemonError> {
        let base = dir.as_ref();
        let consensus_store = DiskStore::open(base.join("consensus"))?;
        let meta_store = DiskStore::open(base.join("meta"))?;
        Self::with_stores(config, consensus_store, meta_store)
    }
}

impl<S: KeyValueStore> JiopadNode<S> {
    pub fn with_stores(
        config: NodeConfig,
        consensus_store: S,
        aux_store: S,
    ) -> Result<Self, DaemonError> {
        let shared_store = Arc::new(aux_store);
        let params = Params::from(config.network);
        let engine = Arc::new(ConsensusEngine::new(params, consensus_store)?);
        let notifier = Arc::new(NotificationHub::new());
        let mempool = Arc::new(RwLock::new(Mempool::new(
            config.max_block_mass,
            config.min_fee_per_gram,
        )));
        let utxo_index = if config.enable_utxo_index {
            Some(Arc::new(UtxoIndex::new(Arc::clone(&shared_store))?))
        } else {
            None
        };
        let index_processor = utxo_index
            .as_ref()
            .map(|idx| Arc::new(IndexProcessor::new(Arc::clone(idx))));
        let consensus_manager = Arc::new(
            ConsensusManager::new(engine, index_processor.clone(), Some(Arc::clone(&notifier)))
                .with_mempool(Arc::clone(&mempool)),
        );
        let address_manager = Arc::new(AddressManager::new(shared_store, 1_024));
        let connection_manager = Arc::new(ConnectionManager::new(
            ConnectionConfig::default(),
            Arc::clone(&address_manager),
        ));
        let hub = Arc::new(Hub::new(64));
        let flow_context = Arc::new(FlowContext::new(
            Arc::clone(&consensus_manager),
            Arc::clone(&mempool),
            Arc::clone(&address_manager),
            Arc::clone(&hub),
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
        let rpc_counters = Arc::new(TowerCounters::default());
        Ok(Self {
            consensus_manager,
            index_processor,
            mempool,
            utxo_index,
            address_manager,
            connection_manager,
            notifier,
            hub,
            flow_context,
            perf,
            rpc_counters,
            rpc,
        })
    }

    fn local_version(&self) -> VersionMessage {
        VersionMessage {
            protocol_version: ProtocolVersion::V6,
            services: 1,
            timestamp_ms: unix_now(),
            network: self.consensus_manager.params().network_name(),
            user_agent: format!("rusty-jio/{}", env!("CARGO_PKG_VERSION")),
            disable_relay_tx: false,
            subnetwork_id: None,
        }
    }

    fn run_peer_flow_loop(
        &self,
        stream: &mut TcpStream,
        peer_addr: SocketAddr,
        is_outbound: bool,
        outcome: jio_p2p::handshake::HandshakeOutcome,
    ) -> Result<(), DaemonError> {
        struct PeerGuard<'a, S: KeyValueStore> {
            node: &'a JiopadNode<S>,
            addr: SocketAddr,
            registered_conn: bool,
        }

        impl<S: KeyValueStore> Drop for PeerGuard<'_, S> {
            fn drop(&mut self) {
                self.node.hub.unregister_peer(self.addr);
                if self.registered_conn {
                    self.node.connection_manager.unregister_peer(self.addr);
                }
            }
        }

        let peer = Peer::new(
            peer_addr,
            outcome.negotiated_version,
            outcome.peer_version.user_agent.clone(),
            is_outbound,
            outcome.peer_version.services,
        );
        self.hub.register_peer(peer)?;
        let mut guard = PeerGuard {
            node: self,
            addr: peer_addr,
            registered_conn: false,
        };
        self.connection_manager.register_peer(
            peer_addr,
            is_outbound,
            outcome.peer_version.user_agent,
            outcome.negotiated_version as u32,
        )?;
        guard.registered_conn = true;

        let router = V6FlowRouter::new(Arc::clone(&self.flow_context), peer_addr);
        'peer: while let Ok(msg) = read_frame(stream) {
            let Ok(replies) = router.handle_message(msg) else {
                break;
            };
            for reply in replies {
                if write_frame(stream, &reply).is_err() {
                    break 'peer;
                }
            }
        }
        Ok(())
    }

    /// Serves an inbound P2P TCP peer connection using [`perform_responder_handshake`] and [`V6FlowRouter`].
    pub fn serve_p2p_peer(
        &self,
        stream: &mut TcpStream,
        peer_addr: SocketAddr,
    ) -> Result<(), DaemonError> {
        let outcome = perform_responder_handshake(stream, &self.local_version())?;
        self.run_peer_flow_loop(stream, peer_addr, false, outcome)
    }

    /// Connects to an outbound P2P peer using [`perform_initiator_handshake`] and runs [`V6FlowRouter`].
    pub fn connect_p2p_peer(&self, peer_addr: SocketAddr) -> Result<(), DaemonError> {
        let mut stream = TcpStream::connect_timeout(&peer_addr, P2P_CONNECT_TIMEOUT)?;
        let _ = stream.set_read_timeout(Some(P2P_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(P2P_IO_TIMEOUT));
        let outcome = perform_initiator_handshake(&mut stream, &self.local_version())?;
        self.run_peer_flow_loop(&mut stream, peer_addr, true, outcome)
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
        let mined = node.mine_one_block(&addr, 5_000_000).unwrap();
        assert!(mined.is_some());
        let dag = node.rpc.get_block_dag_info().unwrap();
        assert_eq!(dag.tip_hashes, vec![mined.unwrap()]);
    }
}
