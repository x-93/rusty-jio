use crate::error::RpcResult;
use crate::model::*;

/// Core RPC API implemented by [`jio_rpc_service::RpcCoreService`] and remote clients.
pub trait RpcApi: Send + Sync {
    fn ping(&self) -> RpcResult<PingResponse>;
    fn get_info(&self) -> RpcResult<GetInfoResponse>;
    fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse>;
    fn get_block(&self, req: GetBlockRequest) -> RpcResult<GetBlockResponse>;
    fn submit_block(&self, req: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse>;
    fn get_block_template(
        &self,
        req: GetBlockTemplateRequest,
    ) -> RpcResult<GetBlockTemplateResponse>;
    fn submit_transaction(
        &self,
        req: SubmitTransactionRequest,
    ) -> RpcResult<SubmitTransactionResponse>;
    fn get_balances_by_addresses(
        &self,
        req: GetBalancesByAddressesRequest,
    ) -> RpcResult<GetBalancesByAddressesResponse>;
    fn get_mempool_entries(&self) -> RpcResult<GetMempoolEntriesResponse>;
    fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse>;
}
