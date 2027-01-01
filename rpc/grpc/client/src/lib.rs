//! gRPC client implementing [`jio_rpc_core::RpcApi`] over framed TCP streams.

use std::net::SocketAddr;
use std::net::TcpStream;

use jio_grpc_core::{
    GrpcError, decode_response, encode_request, read_grpc_frame, write_grpc_frame,
};
use jio_rpc_core::model::*;
use jio_rpc_core::{RpcApi, RpcError, RpcResult};

/// Synchronous gRPC client connecting to a [`jio_grpc_server::GrpcServer`].
pub struct GrpcClient {
    addr: SocketAddr,
}

impl GrpcClient {
    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    pub fn call(&self, req: RpcRequest) -> Result<RpcResponse, GrpcError> {
        let mut stream = TcpStream::connect(self.addr)?;
        let bytes = encode_request(&req)?;
        write_grpc_frame(&mut stream, &bytes)?;
        let resp_bytes = read_grpc_frame(&mut stream)?;
        decode_response(&resp_bytes)
    }
}

fn map_grpc(err: GrpcError) -> RpcError {
    RpcError::Internal(err.to_string())
}

impl RpcApi for GrpcClient {
    fn ping(&self) -> RpcResult<PingResponse> {
        match self.call(RpcRequest::Ping).map_err(map_grpc)? {
            RpcResponse::Ping(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_info(&self) -> RpcResult<GetInfoResponse> {
        match self.call(RpcRequest::GetInfo).map_err(map_grpc)? {
            RpcResponse::GetInfo(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse> {
        match self.call(RpcRequest::GetBlockDagInfo).map_err(map_grpc)? {
            RpcResponse::GetBlockDagInfo(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block(&self, req: GetBlockRequest) -> RpcResult<GetBlockResponse> {
        match self.call(RpcRequest::GetBlock(req)).map_err(map_grpc)? {
            RpcResponse::GetBlock(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_blocks(&self, req: GetBlocksRequest) -> RpcResult<GetBlocksResponse> {
        match self.call(RpcRequest::GetBlocks(req)).map_err(map_grpc)? {
            RpcResponse::GetBlocks(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn submit_block(&self, req: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse> {
        match self.call(RpcRequest::SubmitBlock(req)).map_err(map_grpc)? {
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
            .call(RpcRequest::GetBlockTemplate(req))
            .map_err(map_grpc)?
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
            .call(RpcRequest::SubmitTransaction(req))
            .map_err(map_grpc)?
        {
            RpcResponse::SubmitTransaction(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_transaction(&self, req: GetTransactionRequest) -> RpcResult<GetTransactionResponse> {
        match self
            .call(RpcRequest::GetTransaction(req))
            .map_err(map_grpc)?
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
            .call(RpcRequest::GetBalancesByAddresses(req))
            .map_err(map_grpc)?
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
            .call(RpcRequest::GetUtxosByAddresses(req))
            .map_err(map_grpc)?
        {
            RpcResponse::GetUtxosByAddresses(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_coin_supply(&self) -> RpcResult<GetCoinSupplyResponse> {
        match self.call(RpcRequest::GetCoinSupply).map_err(map_grpc)? {
            RpcResponse::GetCoinSupply(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_block_reward(&self) -> RpcResult<GetBlockRewardResponse> {
        match self.call(RpcRequest::GetBlockReward).map_err(map_grpc)? {
            RpcResponse::GetBlockReward(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_halving(&self) -> RpcResult<GetHalvingResponse> {
        match self.call(RpcRequest::GetHalving).map_err(map_grpc)? {
            RpcResponse::GetHalving(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_fee_estimate(&self) -> RpcResult<GetFeeEstimateResponse> {
        match self.call(RpcRequest::GetFeeEstimate).map_err(map_grpc)? {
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
            .call(RpcRequest::EstimateNetworkHashesPerSecond(req))
            .map_err(map_grpc)?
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
            .call(RpcRequest::GetTransactionsByAddresses(req))
            .map_err(map_grpc)?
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
            .call(RpcRequest::GetMempoolEntries(req))
            .map_err(map_grpc)?
        {
            RpcResponse::GetMempoolEntries(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }

    fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse> {
        match self.call(RpcRequest::GetPeerInfo).map_err(map_grpc)? {
            RpcResponse::GetPeerInfo(r) => Ok(r),
            RpcResponse::Error(e) => Err(RpcError::Internal(e)),
            _ => Err(RpcError::Internal("unexpected RPC response".into())),
        }
    }
}
