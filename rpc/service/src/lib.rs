//! Unified RPC backend orchestrating consensus, mempool, UTXO index, and peer state.

use std::sync::{Arc, RwLock};

use jio_connectionmanager::ConnectionManager;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensusmanager::ConsensusManager;
use jio_core::time::unix_now as unix_now_ms;
use jio_database::KeyValueStore;
use jio_index_core::UtxoIndexApi;
use jio_mining::block_template::{BlockTemplateRequest, build_block_template};
use jio_mining::mempool::Mempool;
use jio_notify::notifier::NotificationHub;
use jio_rpc_core::model::*;
use jio_rpc_core::{RpcApi, RpcError, RpcResult};
use jio_utxoindex::UtxoIndex;

/// Core RPC service implementation backed by node subsystems.
pub struct RpcCoreService<S: KeyValueStore> {
    p2p_id: String,
    consensus_manager: Arc<ConsensusManager<S>>,
    mempool: Arc<RwLock<Mempool>>,
    utxo_index: Option<Arc<UtxoIndex<S>>>,
    connection_manager: Arc<ConnectionManager<S>>,
    notifier: Option<Arc<NotificationHub>>,
}

impl<S: KeyValueStore> RpcCoreService<S> {
    pub fn new(
        p2p_id: impl Into<String>,
        consensus_manager: Arc<ConsensusManager<S>>,
        mempool: Arc<RwLock<Mempool>>,
        utxo_index: Option<Arc<UtxoIndex<S>>>,
        connection_manager: Arc<ConnectionManager<S>>,
        notifier: Option<Arc<NotificationHub>>,
    ) -> Self {
        Self {
            p2p_id: p2p_id.into(),
            consensus_manager,
            mempool,
            utxo_index,
            connection_manager,
            notifier,
        }
    }

    pub fn notifier(&self) -> Option<&Arc<NotificationHub>> {
        self.notifier.as_ref()
    }
}

impl<S: KeyValueStore> RpcApi for RpcCoreService<S> {
    fn ping(&self) -> RpcResult<PingResponse> {
        Ok(PingResponse { pong: true })
    }

    fn get_info(&self) -> RpcResult<GetInfoResponse> {
        let mempool_size = self
            .mempool
            .read()
            .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?
            .len() as u64;
        Ok(GetInfoResponse {
            p2p_id: self.p2p_id.clone(),
            mempool_size,
            server_version: env!("CARGO_PKG_VERSION").to_string(),
            is_utxo_indexed: self.utxo_index.is_some(),
            is_synced: true,
            network_name: self.consensus_manager.params().network_id.clone(),
        })
    }

    fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse> {
        let tips = self
            .consensus_manager
            .get_tips()
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        let vs = self
            .consensus_manager
            .engine()
            .get_virtual_state()
            .map_err(|e| RpcError::Consensus(e.to_string()))?
            .ok_or_else(|| RpcError::Consensus("missing virtual state".into()))?;
        let params = self.consensus_manager.params();
        Ok(GetBlockDagInfoResponse {
            network_name: params.network_id.clone(),
            tip_hashes: tips,
            virtual_daa_score: vs.daa_score,
            difficulty_bits: vs.bits,
            pruning_point_hash: params.genesis.hash,
            sink: vs.ghostdag_data.selected_parent,
        })
    }

    fn get_block(&self, req: GetBlockRequest) -> RpcResult<GetBlockResponse> {
        let mut block = self
            .consensus_manager
            .get_block(req.hash)
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        if !req.include_transactions {
            if let Some(ref mut blk) = block {
                blk.transactions.clear();
            }
        }
        Ok(GetBlockResponse { block })
    }

    fn submit_block(&self, req: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse> {
        let hash = self
            .consensus_manager
            .submit_block(&req.block)
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        Ok(SubmitBlockResponse {
            accepted: true,
            hash,
        })
    }

    fn get_block_template(
        &self,
        req: GetBlockTemplateRequest,
    ) -> RpcResult<GetBlockTemplateResponse> {
        let coinbase_data = make_coinbase_data(&req.pay_address, req.extra_data)?;
        let vs = self
            .consensus_manager
            .engine()
            .get_virtual_state()
            .map_err(|e| RpcError::Consensus(e.to_string()))?
            .ok_or_else(|| RpcError::Consensus("missing virtual state".into()))?;
        let params = self.consensus_manager.params();
        let mempool = self
            .mempool
            .read()
            .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?;
        let block = build_block_template(
            &mempool,
            &BlockTemplateRequest {
                parents: vs.parents,
                timestamp_ms: unix_now_ms(),
                bits: vs.bits,
                daa_score: vs.daa_score.saturating_add(1),
                blue_work: vs.ghostdag_data.blue_work,
                blue_score: vs.ghostdag_data.blue_score.saturating_add(1),
                pruning_point: params.genesis.hash,
                utxo_commitment: vs.utxo_commitment,
                base_subsidy: params.pre_deflationary_phase_base_subsidy,
                coinbase_data,
                max_block_mass: params.max_block_mass,
            },
        )
        .map_err(|e| RpcError::Mining(e.to_string()))?;
        Ok(GetBlockTemplateResponse {
            block,
            is_synced: true,
        })
    }

    fn submit_transaction(
        &self,
        req: SubmitTransactionRequest,
    ) -> RpcResult<SubmitTransactionResponse> {
        let id = jio_consensus_core::hashing::tx::id(&req.transaction);
        let mut mempool = self
            .mempool
            .write()
            .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?;
        mempool
            .insert(req.transaction, 1_000, 1_000)
            .map_err(|e| RpcError::Mempool(e.to_string()))?;
        Ok(SubmitTransactionResponse { transaction_id: id })
    }

    fn get_balances_by_addresses(
        &self,
        req: GetBalancesByAddressesRequest,
    ) -> RpcResult<GetBalancesByAddressesResponse> {
        let Some(ref idx) = self.utxo_index else {
            return Err(RpcError::InvalidRequest("utxo index is disabled".into()));
        };
        let mut entries = Vec::with_capacity(req.addresses.len());
        for addr_str in req.addresses {
            let addr = jio_addresses::Address::decode(&addr_str)
                .map_err(|e| RpcError::InvalidRequest(format!("invalid address: {e}")))?;
            let spk = ScriptPublicKey::new(addr.version as u16, addr.payload);
            let balance = idx.get_balance_by_script(&spk);
            entries.push(AddressBalanceEntry {
                address: addr_str,
                balance,
            });
        }
        Ok(GetBalancesByAddressesResponse { entries })
    }

    fn get_mempool_entries(&self) -> RpcResult<GetMempoolEntriesResponse> {
        let mempool = self
            .mempool
            .read()
            .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?;
        let entries = mempool
            .prioritized_entries()
            .into_iter()
            .map(|(id, e)| RpcMempoolEntry {
                transaction_id: id,
                fee: e.fee,
                mass: e.mass,
            })
            .collect();
        Ok(GetMempoolEntriesResponse { entries })
    }

    fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse> {
        let peers = self
            .connection_manager
            .connected_peers()
            .into_iter()
            .map(|p| RpcPeerInfo {
                address: p.addr.to_string(),
                is_outbound: p.is_outbound,
                user_agent: p.user_agent,
                protocol_version: p.protocol_version,
            })
            .collect();
        Ok(GetPeerInfoResponse { peers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_addressmanager::AddressManager;
    use jio_connectionmanager::ConnectionConfig;
    use jio_consensus::consensus::ConsensusEngine;
    use jio_consensus_core::config::params::NetworkParams;
    use jio_consensus_core::network::{NetworkId, NetworkType};
    use jio_database::MemoryStore;

    #[test]
    fn rpc_service_serves_info_and_dag_info() {
        let db = Arc::new(MemoryStore::default());
        let params = NetworkParams::from_network(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let consensus_mgr = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 32));
        let conn_mgr = Arc::new(ConnectionManager::new(
            ConnectionConfig::default(),
            addr_mgr,
        ));

        let svc = RpcCoreService::new("node-1", consensus_mgr, mempool, None, conn_mgr, None);
        assert!(svc.ping().unwrap().pong);
        let info = svc.get_info().unwrap();
        assert_eq!(info.p2p_id, "node-1");
        let dag = svc.get_block_dag_info().unwrap();
        assert_eq!(dag.tip_hashes, vec![genesis]);
    }
}
