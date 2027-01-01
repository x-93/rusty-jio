//! wRPC client supporting Borsh and JSON encodings over TCP streams.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};

use jio_rpc_core::model::*;
use jio_rpc_core::{RpcApi, RpcError, RpcResult};
use jio_wrpc_server::{MAX_WRPC_FRAME_BYTES, WrpcEncoding};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WrpcClientError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Codec(String),
    #[error("frame size {0} exceeds {MAX_WRPC_FRAME_BYTES}")]
    FrameTooLarge(usize),
}

pub struct WrpcClient {
    addr: SocketAddr,
    encoding: WrpcEncoding,
}

impl WrpcClient {
    pub fn new(addr: SocketAddr, encoding: WrpcEncoding) -> Self {
        Self { addr, encoding }
    }

    pub fn call(&self, req: &RpcRequest) -> Result<RpcResponse, WrpcClientError> {
        let payload = match self.encoding {
            WrpcEncoding::Borsh => {
                borsh::to_vec(req).map_err(|e| WrpcClientError::Codec(e.to_string()))?
            }
            WrpcEncoding::Json => {
                serde_json::to_vec(req).map_err(|e| WrpcClientError::Codec(e.to_string()))?
            }
        };
        if payload.len() > MAX_WRPC_FRAME_BYTES {
            return Err(WrpcClientError::FrameTooLarge(payload.len()));
        }
        let mut stream = TcpStream::connect(self.addr)?;
        let len = u32::try_from(payload.len())
            .map_err(|_| WrpcClientError::FrameTooLarge(payload.len()))?;
        stream.write_all(&len.to_le_bytes())?;
        stream.write_all(&payload)?;
        stream.flush()?;

        let mut resp_len_buf = [0u8; 4];
        stream.read_exact(&mut resp_len_buf)?;
        let resp_len = u32::from_le_bytes(resp_len_buf) as usize;
        if resp_len > MAX_WRPC_FRAME_BYTES {
            return Err(WrpcClientError::FrameTooLarge(resp_len));
        }
        let mut resp_buf = vec![0u8; resp_len];
        stream.read_exact(&mut resp_buf)?;

        match self.encoding {
            WrpcEncoding::Borsh => {
                borsh::from_slice(&resp_buf).map_err(|e| WrpcClientError::Codec(e.to_string()))
            }
            WrpcEncoding::Json => {
                serde_json::from_slice(&resp_buf).map_err(|e| WrpcClientError::Codec(e.to_string()))
            }
        }
    }
}

fn map_wrpc(err: WrpcClientError) -> RpcError {
    RpcError::Internal(err.to_string())
}

impl RpcApi for WrpcClient {
    fn ping(&self) -> RpcResult<PingResponse> {
        match self.call(&RpcRequest::Ping).map_err(map_wrpc)? {
            RpcResponse::Ping(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_info(&self) -> RpcResult<GetInfoResponse> {
        match self.call(&RpcRequest::GetInfo).map_err(map_wrpc)? {
            RpcResponse::GetInfo(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse> {
        match self.call(&RpcRequest::GetBlockDagInfo).map_err(map_wrpc)? {
            RpcResponse::GetBlockDagInfo(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block(&self, req: GetBlockRequest) -> RpcResult<GetBlockResponse> {
        match self.call(&RpcRequest::GetBlock(req)).map_err(map_wrpc)? {
            RpcResponse::GetBlock(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_blocks(&self, req: GetBlocksRequest) -> RpcResult<GetBlocksResponse> {
        match self.call(&RpcRequest::GetBlocks(req)).map_err(map_wrpc)? {
            RpcResponse::GetBlocks(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn submit_block(&self, req: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse> {
        match self.call(&RpcRequest::SubmitBlock(req)).map_err(map_wrpc)? {
            RpcResponse::SubmitBlock(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block_template(
        &self,
        req: GetBlockTemplateRequest,
    ) -> RpcResult<GetBlockTemplateResponse> {
        match self
            .call(&RpcRequest::GetBlockTemplate(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::GetBlockTemplate(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn submit_transaction(
        &self,
        req: SubmitTransactionRequest,
    ) -> RpcResult<SubmitTransactionResponse> {
        match self
            .call(&RpcRequest::SubmitTransaction(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::SubmitTransaction(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_transaction(&self, req: GetTransactionRequest) -> RpcResult<GetTransactionResponse> {
        match self
            .call(&RpcRequest::GetTransaction(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::GetTransaction(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_balances_by_addresses(
        &self,
        req: GetBalancesByAddressesRequest,
    ) -> RpcResult<GetBalancesByAddressesResponse> {
        match self
            .call(&RpcRequest::GetBalancesByAddresses(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::GetBalancesByAddresses(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_utxos_by_addresses(
        &self,
        req: GetUtxosByAddressesRequest,
    ) -> RpcResult<GetUtxosByAddressesResponse> {
        match self
            .call(&RpcRequest::GetUtxosByAddresses(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::GetUtxosByAddresses(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_coin_supply(&self) -> RpcResult<GetCoinSupplyResponse> {
        match self.call(&RpcRequest::GetCoinSupply).map_err(map_wrpc)? {
            RpcResponse::GetCoinSupply(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block_reward(&self) -> RpcResult<GetBlockRewardResponse> {
        match self.call(&RpcRequest::GetBlockReward).map_err(map_wrpc)? {
            RpcResponse::GetBlockReward(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_halving(&self) -> RpcResult<GetHalvingResponse> {
        match self.call(&RpcRequest::GetHalving).map_err(map_wrpc)? {
            RpcResponse::GetHalving(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_fee_estimate(&self) -> RpcResult<GetFeeEstimateResponse> {
        match self.call(&RpcRequest::GetFeeEstimate).map_err(map_wrpc)? {
            RpcResponse::GetFeeEstimate(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn estimate_network_hashes_per_second(
        &self,
        req: EstimateNetworkHashesPerSecondRequest,
    ) -> RpcResult<EstimateNetworkHashesPerSecondResponse> {
        match self
            .call(&RpcRequest::EstimateNetworkHashesPerSecond(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::EstimateNetworkHashesPerSecond(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_transactions_by_addresses(
        &self,
        req: GetTransactionsByAddressesRequest,
    ) -> RpcResult<GetTransactionsByAddressesResponse> {
        match self
            .call(&RpcRequest::GetTransactionsByAddresses(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::GetTransactionsByAddresses(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_mempool_entries(
        &self,
        req: GetMempoolEntriesRequest,
    ) -> RpcResult<GetMempoolEntriesResponse> {
        match self
            .call(&RpcRequest::GetMempoolEntries(req))
            .map_err(map_wrpc)?
        {
            RpcResponse::GetMempoolEntries(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse> {
        match self.call(&RpcRequest::GetPeerInfo).map_err(map_wrpc)? {
            RpcResponse::GetPeerInfo(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use jio_wrpc_server::WrpcServer;

    struct MockRpcService;

    impl RpcApi for MockRpcService {
        fn ping(&self) -> RpcResult<PingResponse> {
            Ok(PingResponse { pong: true })
        }
        fn get_info(&self) -> RpcResult<GetInfoResponse> {
            Ok(GetInfoResponse {
                p2p_id: "wrpc-node".into(),
                mempool_size: 0,
                server_version: "0.1.0".into(),
                is_utxo_indexed: true,
                is_synced: true,
                network_name: "jio-devnet".into(),
            })
        }
        fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse> {
            Err(RpcError::NotFound("mock".into()))
        }
        fn get_block(&self, _: GetBlockRequest) -> RpcResult<GetBlockResponse> {
            Ok(GetBlockResponse {
                block: None,
                verbose_data: None,
            })
        }
        fn get_blocks(&self, _: GetBlocksRequest) -> RpcResult<GetBlocksResponse> {
            Ok(GetBlocksResponse {
                block_hashes: Vec::new(),
                blocks: Vec::new(),
            })
        }
        fn submit_block(&self, _: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse> {
            Err(RpcError::NotFound("mock".into()))
        }
        fn get_block_template(
            &self,
            _: GetBlockTemplateRequest,
        ) -> RpcResult<GetBlockTemplateResponse> {
            Err(RpcError::NotFound("mock".into()))
        }
        fn submit_transaction(
            &self,
            _: SubmitTransactionRequest,
        ) -> RpcResult<SubmitTransactionResponse> {
            Err(RpcError::NotFound("mock".into()))
        }
        fn get_transaction(&self, _: GetTransactionRequest) -> RpcResult<GetTransactionResponse> {
            Ok(GetTransactionResponse {
                transaction: None,
                block_hash: None,
                block_daa_score: None,
                is_in_mempool: false,
            })
        }
        fn get_balances_by_addresses(
            &self,
            _: GetBalancesByAddressesRequest,
        ) -> RpcResult<GetBalancesByAddressesResponse> {
            Ok(GetBalancesByAddressesResponse {
                entries: Vec::new(),
            })
        }
        fn get_utxos_by_addresses(
            &self,
            _: GetUtxosByAddressesRequest,
        ) -> RpcResult<GetUtxosByAddressesResponse> {
            Ok(GetUtxosByAddressesResponse {
                entries: Vec::new(),
            })
        }
        fn get_coin_supply(&self) -> RpcResult<GetCoinSupplyResponse> {
            Ok(GetCoinSupplyResponse {
                circulating_sompi: 0,
                max_sompi: 0,
            })
        }
        fn get_block_reward(&self) -> RpcResult<GetBlockRewardResponse> {
            Ok(GetBlockRewardResponse {
                block_reward_sompi: 0,
                daa_score: 0,
            })
        }
        fn get_halving(&self) -> RpcResult<GetHalvingResponse> {
            Ok(GetHalvingResponse {
                next_halving_daa_score: 0,
                next_halving_timestamp: 0,
                next_halving_amount_sompi: 0,
            })
        }
        fn get_fee_estimate(&self) -> RpcResult<GetFeeEstimateResponse> {
            Ok(GetFeeEstimateResponse {
                estimate: RpcFeeEstimate {
                    priority_bucket: RpcFeerateBucket {
                        feerate: 1,
                        estimated_seconds: 1,
                    },
                    normal_buckets: Vec::new(),
                    low_buckets: Vec::new(),
                },
            })
        }
        fn estimate_network_hashes_per_second(
            &self,
            _: EstimateNetworkHashesPerSecondRequest,
        ) -> RpcResult<EstimateNetworkHashesPerSecondResponse> {
            Ok(EstimateNetworkHashesPerSecondResponse {
                network_hashes_per_second: 0,
            })
        }
        fn get_transactions_by_addresses(
            &self,
            _: GetTransactionsByAddressesRequest,
        ) -> RpcResult<GetTransactionsByAddressesResponse> {
            Ok(GetTransactionsByAddressesResponse {
                total_count: 0,
                entries: Vec::new(),
            })
        }
        fn get_mempool_entries(
            &self,
            _: GetMempoolEntriesRequest,
        ) -> RpcResult<GetMempoolEntriesResponse> {
            Ok(GetMempoolEntriesResponse {
                entries: Vec::new(),
            })
        }
        fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse> {
            Ok(GetPeerInfoResponse { peers: Vec::new() })
        }
    }

    #[test]
    fn wrpc_json_and_borsh_roundtrip_over_tcp() {
        let service: Arc<dyn RpcApi> = Arc::new(MockRpcService);

        for encoding in [WrpcEncoding::Borsh, WrpcEncoding::Json] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let server = WrpcServer::new(Arc::clone(&service), encoding);
            let handle = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                server.serve_one(&mut stream).unwrap();
            });
            let client = WrpcClient::new(addr, encoding);
            let info = client.get_info().unwrap();
            assert_eq!(info.p2p_id, "wrpc-node");
            handle.join().unwrap();
        }
    }
}
