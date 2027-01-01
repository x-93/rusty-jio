//! Unified RPC backend orchestrating consensus, mempool, UTXO index, and peer state.

pub mod collector;
pub mod converter;

use std::sync::{Arc, RwLock};

use jio_connectionmanager::ConnectionManager;
use jio_consensus_core::constants::MAX_SOMPI;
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

    fn compute_is_synced(&self) -> bool {
        if self.connection_manager.peer_count() == 0 {
            return true;
        }
        let Ok(Some(vs)) = self.consensus_manager.engine().get_virtual_state() else {
            return false;
        };
        let tip_hash = vs.ghostdag_data.selected_parent;
        if tip_hash == jio_consensus_core::blockhash::ORIGIN {
            return false;
        }
        let tip_ts = self
            .consensus_manager
            .get_header(tip_hash)
            .ok()
            .flatten()
            .map(|h| h.timestamp)
            .unwrap_or(vs.past_median_time);
        unix_now_ms().saturating_sub(tip_ts) <= 600_000
    }
}

fn difficulty_from_bits(bits: u32) -> f64 {
    let exp = (bits >> 24) & 0xff;
    let mant = (bits & 0x007f_ffff).max(1) as f64;
    (0x007f_ffff_u32 as f64 / mant) * 256_f64.powi(0x20_i32 - exp as i32)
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
            is_synced: self.compute_is_synced(),
            network_name: self.consensus_manager.params().network_name(),
        })
    }

    fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse> {
        let tips = self
            .consensus_manager
            .get_tips()
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        let engine = self.consensus_manager.engine();
        let vs = engine
            .get_virtual_state()
            .map_err(|e| RpcError::Consensus(e.to_string()))?
            .ok_or_else(|| RpcError::Consensus("missing virtual state".into()))?;
        let params = self.consensus_manager.params();
        let count = vs.ghostdag_data.blue_score.saturating_add(1);
        Ok(GetBlockDagInfoResponse {
            network_name: params.network_name(),
            block_count: count,
            header_count: count,
            tip_hashes: tips,
            difficulty: difficulty_from_bits(vs.bits),
            past_median_time: vs.past_median_time,
            virtual_parent_hashes: vs.parents.clone(),
            virtual_daa_score: vs.daa_score,
            difficulty_bits: vs.bits,
            pruning_point_hash: engine.current_pruning_point(),
            sink: vs.ghostdag_data.selected_parent,
        })
    }

    fn get_block(&self, req: GetBlockRequest) -> RpcResult<GetBlockResponse> {
        let mut block = self
            .consensus_manager
            .get_block(req.hash)
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        if !req.include_transactions
            && let Some(ref mut blk) = block
        {
            blk.transactions.clear();
        }
        let verbose_data = if block.is_some() {
            converter::consensus::build_block_verbose_data(&self.consensus_manager, req.hash)
        } else {
            None
        };
        Ok(GetBlockResponse {
            block,
            verbose_data,
        })
    }

    fn get_blocks(&self, req: GetBlocksRequest) -> RpcResult<GetBlocksResponse> {
        let mut queue = std::collections::VecDeque::new();
        let mut visited = std::collections::HashSet::new();
        if let Some(low) = req.low_hash {
            queue.push_back(low);
        } else {
            if let Ok(tips) = self.consensus_manager.get_tips() {
                for t in tips {
                    queue.push_back(t);
                }
            }
            if let Ok(Some(vs)) = self.consensus_manager.engine().get_virtual_state() {
                queue.push_back(vs.ghostdag_data.selected_parent);
            }
        }

        let mut block_hashes = Vec::new();
        let mut blocks = Vec::new();

        while let Some(hash) = queue.pop_front() {
            if block_hashes.len() >= 100 {
                break;
            }
            if !visited.insert(hash) {
                continue;
            }
            let Some(mut blk) = self
                .consensus_manager
                .get_block(hash)
                .map_err(|e| RpcError::Consensus(e.to_string()))?
            else {
                continue;
            };
            for &p in blk.header.direct_parents() {
                if !visited.contains(&p) {
                    queue.push_back(p);
                }
            }
            block_hashes.push(hash);
            if req.include_blocks {
                if !req.include_transactions {
                    blk.transactions.clear();
                }
                let verbose_data =
                    converter::consensus::build_block_verbose_data(&self.consensus_manager, hash);
                blocks.push(GetBlockResponse {
                    block: Some(blk),
                    verbose_data,
                });
            }
        }

        Ok(GetBlocksResponse {
            block_hashes,
            blocks,
        })
    }

    fn submit_block(&self, req: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse> {
        let hash = self
            .consensus_manager
            .submit_block(&req.block)
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        let tx_ids: Vec<_> = req.block.transactions.iter().map(|t| t.id()).collect();
        if let Ok(mut mempool) = self.mempool.write() {
            mempool.remove_transactions(&tx_ids);
        }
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
        let (blue_score, blue_work, daa_score) =
            if vs.ghostdag_data.selected_parent == jio_consensus_core::blockhash::ORIGIN {
                (
                    1,
                    self.consensus_manager
                        .engine()
                        .calc_block_work(params.genesis.bits),
                    vs.daa_score.saturating_add(1),
                )
            } else {
                let mergeset_size = (vs.ghostdag_data.mergeset_size() as u64).max(1);
                (
                    vs.ghostdag_data.blue_score,
                    vs.ghostdag_data.blue_work,
                    vs.daa_score.saturating_add(mergeset_size),
                )
            };
        let pruning_point = self.consensus_manager.engine().current_pruning_point();
        let block = build_block_template(
            &mempool,
            &BlockTemplateRequest {
                parents: vs.parents,
                timestamp_ms: unix_now_ms(),
                bits: vs.bits,
                daa_score,
                blue_work,
                blue_score,
                pruning_point,
                utxo_commitment: vs.utxo_commitment,
                base_subsidy: self
                    .consensus_manager
                    .engine()
                    .calc_block_subsidy(daa_score),
                coinbase_data,
                max_block_mass: params.max_block_mass,
            },
        )
        .map_err(|e| RpcError::Mining(e.to_string()))?;
        Ok(GetBlockTemplateResponse {
            block,
            is_synced: self.compute_is_synced(),
        })
    }

    fn submit_transaction(
        &self,
        req: SubmitTransactionRequest,
    ) -> RpcResult<SubmitTransactionResponse> {
        let id = jio_consensus_core::hashing::tx::id(&req.transaction);
        let (mass, fee) = self
            .consensus_manager
            .engine()
            .validate_mempool_tx(&req.transaction)
            .map_err(|e| RpcError::Mempool(e.to_string()))?;
        let mut mempool = self
            .mempool
            .write()
            .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?;
        mempool
            .insert(req.transaction, mass, fee)
            .map_err(|e| RpcError::Mempool(e.to_string()))?;
        drop(mempool);
        self.consensus_manager.notify_new_block_template();
        Ok(SubmitTransactionResponse { transaction_id: id })
    }

    fn get_transaction(&self, req: GetTransactionRequest) -> RpcResult<GetTransactionResponse> {
        {
            let mempool = self
                .mempool
                .read()
                .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?;
            if let Some(entry) = mempool.get(&req.transaction_id) {
                return Ok(GetTransactionResponse {
                    transaction: Some(entry.tx.clone()),
                    block_hash: None,
                    block_daa_score: None,
                    is_in_mempool: true,
                });
            }
        }

        let mut queue = std::collections::VecDeque::new();
        let mut visited = std::collections::HashSet::new();
        if let Ok(tips) = self.consensus_manager.get_tips() {
            for t in tips {
                queue.push_back(t);
            }
        }
        if let Ok(Some(vs)) = self.consensus_manager.engine().get_virtual_state() {
            queue.push_back(vs.ghostdag_data.selected_parent);
        }

        while let Some(hash) = queue.pop_front() {
            if visited.len() >= 2_000 || !visited.insert(hash) {
                continue;
            }
            let Some(blk) = self
                .consensus_manager
                .get_block(hash)
                .map_err(|e| RpcError::Consensus(e.to_string()))?
            else {
                continue;
            };
            for tx in &blk.transactions {
                if jio_consensus_core::hashing::tx::id(tx) == req.transaction_id {
                    return Ok(GetTransactionResponse {
                        transaction: Some(tx.clone()),
                        block_hash: Some(hash),
                        block_daa_score: Some(blk.header.daa_score),
                        is_in_mempool: false,
                    });
                }
            }
            for &p in blk.header.direct_parents() {
                if !visited.contains(&p) {
                    queue.push_back(p);
                }
            }
        }

        Ok(GetTransactionResponse {
            transaction: None,
            block_hash: None,
            block_daa_score: None,
            is_in_mempool: false,
        })
    }

    fn get_balances_by_addresses(
        &self,
        req: GetBalancesByAddressesRequest,
    ) -> RpcResult<GetBalancesByAddressesResponse> {
        const MAX_RPC_ADDRESSES: usize = 1_000;
        if req.addresses.len() > MAX_RPC_ADDRESSES {
            return Err(RpcError::InvalidRequest(format!(
                "too many addresses: {} (max {MAX_RPC_ADDRESSES})",
                req.addresses.len()
            )));
        }
        let Some(ref idx) = self.utxo_index else {
            return Err(RpcError::InvalidRequest("utxo index is disabled".into()));
        };
        let entries = converter::index::get_balances(idx, req.addresses)?;
        Ok(GetBalancesByAddressesResponse { entries })
    }

    fn get_utxos_by_addresses(
        &self,
        req: GetUtxosByAddressesRequest,
    ) -> RpcResult<GetUtxosByAddressesResponse> {
        const MAX_RPC_ADDRESSES: usize = 1_000;
        if req.addresses.len() > MAX_RPC_ADDRESSES {
            return Err(RpcError::InvalidRequest(format!(
                "too many addresses: {} (max {MAX_RPC_ADDRESSES})",
                req.addresses.len()
            )));
        }
        let Some(ref idx) = self.utxo_index else {
            return Err(RpcError::InvalidRequest("utxo index is disabled".into()));
        };
        let entries = converter::index::get_utxos(idx, req.addresses)?;
        Ok(GetUtxosByAddressesResponse { entries })
    }

    fn get_coin_supply(&self) -> RpcResult<GetCoinSupplyResponse> {
        let circulating_sompi = if let Some(ref idx) = self.utxo_index {
            idx.get_circulating_supply()
        } else {
            let vs = self
                .consensus_manager
                .engine()
                .get_virtual_state()
                .map_err(|e| RpcError::Consensus(e.to_string()))?;
            let daa = vs.map(|v| v.daa_score).unwrap_or(0);
            daa.saturating_mul(
                self.consensus_manager
                    .params()
                    .pre_deflationary_phase_base_subsidy,
            )
        };
        Ok(GetCoinSupplyResponse {
            circulating_sompi,
            max_sompi: MAX_SOMPI,
        })
    }

    fn get_block_reward(&self) -> RpcResult<GetBlockRewardResponse> {
        let vs = self
            .consensus_manager
            .engine()
            .get_virtual_state()
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        let daa_score = vs.map(|v| v.daa_score).unwrap_or(0);
        let block_reward_sompi = self
            .consensus_manager
            .engine()
            .calc_block_subsidy(daa_score.saturating_add(1));
        Ok(GetBlockRewardResponse {
            block_reward_sompi,
            daa_score,
        })
    }

    fn get_halving(&self) -> RpcResult<GetHalvingResponse> {
        let engine = self.consensus_manager.engine();
        let vs = engine
            .get_virtual_state()
            .map_err(|e| RpcError::Consensus(e.to_string()))?;
        let daa_score = vs.map(|v| v.daa_score).unwrap_or(0);
        let params = self.consensus_manager.params();
        let defl_start = params.deflationary_phase_daa_score;
        let phase_len = params.bps().saturating_mul(31_557_600).max(1);
        let next_halving_daa_score = if daa_score < defl_start {
            defl_start
        } else {
            let elapsed = daa_score.saturating_sub(defl_start);
            let step = elapsed / phase_len + 1;
            defl_start.saturating_add(step.saturating_mul(phase_len))
        };
        let next_halving_amount_sompi = engine.calc_block_subsidy(next_halving_daa_score);
        let remaining_blocks = next_halving_daa_score.saturating_sub(daa_score);
        let remaining_secs = remaining_blocks.saturating_mul(params.target_time_per_block) / 1000;
        let next_halving_timestamp = (unix_now_ms() / 1000).saturating_add(remaining_secs);
        Ok(GetHalvingResponse {
            next_halving_daa_score,
            next_halving_timestamp,
            next_halving_amount_sompi,
        })
    }

    fn get_fee_estimate(&self) -> RpcResult<GetFeeEstimateResponse> {
        let mempool = self
            .mempool
            .read()
            .map_err(|_| RpcError::Internal("mempool lock poisoned".into()))?;
        Ok(GetFeeEstimateResponse {
            estimate: converter::feerate_estimate::compute_fee_estimate(&mempool),
        })
    }

    fn estimate_network_hashes_per_second(
        &self,
        req: EstimateNetworkHashesPerSecondRequest,
    ) -> RpcResult<EstimateNetworkHashesPerSecondResponse> {
        let network_hashes_per_second = converter::consensus::estimate_hashrate(
            &self.consensus_manager,
            req.window_size,
            req.start_hash,
        );
        Ok(EstimateNetworkHashesPerSecondResponse {
            network_hashes_per_second,
        })
    }

    fn get_transactions_by_addresses(
        &self,
        req: GetTransactionsByAddressesRequest,
    ) -> RpcResult<GetTransactionsByAddressesResponse> {
        const MAX_RPC_ADDRESSES: usize = 1_000;
        const MAX_TX_HISTORY_LIMIT: u32 = 1_000;
        if req.addresses.len() > MAX_RPC_ADDRESSES {
            return Err(RpcError::InvalidRequest(format!(
                "too many addresses: {} (max {MAX_RPC_ADDRESSES})",
                req.addresses.len()
            )));
        }
        let Some(ref idx) = self.utxo_index else {
            return Err(RpcError::InvalidRequest("utxo index is disabled".into()));
        };
        let limit = req.limit.clamp(1, MAX_TX_HISTORY_LIMIT) as usize;
        let (total_count, entries) =
            converter::index::get_tx_history(idx, req.addresses, limit, req.offset as usize)?;
        Ok(GetTransactionsByAddressesResponse {
            total_count,
            entries,
        })
    }

    fn get_mempool_entries(
        &self,
        req: GetMempoolEntriesRequest,
    ) -> RpcResult<GetMempoolEntriesResponse> {
        if req.filter_transaction_pool {
            return Ok(GetMempoolEntriesResponse {
                entries: Vec::new(),
            });
        }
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
                transaction: e.tx.clone(),
                is_orphan: false,
            })
            .collect();
        Ok(GetMempoolEntriesResponse { entries })
    }

    fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse> {
        Ok(GetPeerInfoResponse {
            peers: converter::protocol::collect_peer_info(&self.connection_manager),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_addressmanager::AddressManager;
    use jio_connectionmanager::ConnectionConfig;
    use jio_consensus::consensus::ConsensusEngine;
    use jio_consensus_core::config::params::Params;
    use jio_consensus_core::network::{NetworkId, NetworkType};
    use jio_database::MemoryStore;

    #[test]
    fn rpc_service_serves_info_and_dag_info() {
        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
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
        assert!(svc.get_coin_supply().unwrap().max_sompi > 0);
        assert_eq!(
            svc.get_fee_estimate().unwrap().estimate.low_buckets[0].feerate,
            1
        );
    }
}
