use crate::error::RpcResult;
use crate::model::*;

/// Core RPC API implemented by [`jio_rpc_service::RpcCoreService`] and remote clients.
pub trait RpcApi: Send + Sync {
    fn ping(&self) -> RpcResult<PingResponse>;
    fn get_info(&self) -> RpcResult<GetInfoResponse>;
    fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse>;
    fn get_block(&self, req: GetBlockRequest) -> RpcResult<GetBlockResponse>;
    fn get_blocks(&self, req: GetBlocksRequest) -> RpcResult<GetBlocksResponse>;
    fn submit_block(&self, req: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse>;
    fn get_block_template(
        &self,
        req: GetBlockTemplateRequest,
    ) -> RpcResult<GetBlockTemplateResponse>;
    fn submit_transaction(
        &self,
        req: SubmitTransactionRequest,
    ) -> RpcResult<SubmitTransactionResponse>;
    fn get_transaction(&self, req: GetTransactionRequest) -> RpcResult<GetTransactionResponse>;
    fn get_balances_by_addresses(
        &self,
        req: GetBalancesByAddressesRequest,
    ) -> RpcResult<GetBalancesByAddressesResponse>;
    fn get_utxos_by_addresses(
        &self,
        req: GetUtxosByAddressesRequest,
    ) -> RpcResult<GetUtxosByAddressesResponse>;
    fn get_coin_supply(&self) -> RpcResult<GetCoinSupplyResponse>;
    fn get_block_reward(&self) -> RpcResult<GetBlockRewardResponse>;
    fn get_halving(&self) -> RpcResult<GetHalvingResponse>;
    fn get_fee_estimate(&self) -> RpcResult<GetFeeEstimateResponse>;
    fn estimate_network_hashes_per_second(
        &self,
        req: EstimateNetworkHashesPerSecondRequest,
    ) -> RpcResult<EstimateNetworkHashesPerSecondResponse>;
    fn get_transactions_by_addresses(
        &self,
        req: GetTransactionsByAddressesRequest,
    ) -> RpcResult<GetTransactionsByAddressesResponse>;
    fn get_mempool_entries(
        &self,
        req: GetMempoolEntriesRequest,
    ) -> RpcResult<GetMempoolEntriesResponse>;
    fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse>;
}
