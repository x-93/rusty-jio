//! Dispatch macros for routing [`jio_rpc_core::model::RpcRequest`] onto [`jio_rpc_core::RpcApi`].

/// Dispatches an [`jio_rpc_core::model::RpcRequest`] onto a `service: &dyn jio_rpc_core::RpcApi`,
/// returning [`jio_rpc_core::model::RpcResponse`].
#[macro_export]
macro_rules! dispatch_rpc_request {
    ($service:expr, $req:expr) => {{
        use $crate::__private::{RpcApi, RpcRequest, RpcResponse};
        let res = match $req {
            RpcRequest::Ping => $service.ping().map(RpcResponse::Ping),
            RpcRequest::GetInfo => $service.get_info().map(RpcResponse::GetInfo),
            RpcRequest::GetBlockDagInfo => $service
                .get_block_dag_info()
                .map(RpcResponse::GetBlockDagInfo),
            RpcRequest::GetBlock(r) => $service.get_block(r).map(RpcResponse::GetBlock),
            RpcRequest::GetBlocks(r) => $service.get_blocks(r).map(RpcResponse::GetBlocks),
            RpcRequest::SubmitBlock(r) => $service.submit_block(r).map(RpcResponse::SubmitBlock),
            RpcRequest::GetBlockTemplate(r) => $service
                .get_block_template(r)
                .map(RpcResponse::GetBlockTemplate),
            RpcRequest::SubmitTransaction(r) => $service
                .submit_transaction(r)
                .map(RpcResponse::SubmitTransaction),
            RpcRequest::GetTransaction(r) => {
                $service.get_transaction(r).map(RpcResponse::GetTransaction)
            }
            RpcRequest::GetBalancesByAddresses(r) => $service
                .get_balances_by_addresses(r)
                .map(RpcResponse::GetBalancesByAddresses),
            RpcRequest::GetUtxosByAddresses(r) => $service
                .get_utxos_by_addresses(r)
                .map(RpcResponse::GetUtxosByAddresses),
            RpcRequest::GetCoinSupply => $service.get_coin_supply().map(RpcResponse::GetCoinSupply),
            RpcRequest::GetBlockReward => {
                $service.get_block_reward().map(RpcResponse::GetBlockReward)
            }
            RpcRequest::GetHalving => $service.get_halving().map(RpcResponse::GetHalving),
            RpcRequest::GetFeeEstimate => {
                $service.get_fee_estimate().map(RpcResponse::GetFeeEstimate)
            }
            RpcRequest::EstimateNetworkHashesPerSecond(r) => $service
                .estimate_network_hashes_per_second(r)
                .map(RpcResponse::EstimateNetworkHashesPerSecond),
            RpcRequest::GetTransactionsByAddresses(r) => $service
                .get_transactions_by_addresses(r)
                .map(RpcResponse::GetTransactionsByAddresses),
            RpcRequest::GetMempoolEntries(r) => $service
                .get_mempool_entries(r)
                .map(RpcResponse::GetMempoolEntries),
            RpcRequest::GetPeerInfo => $service.get_peer_info().map(RpcResponse::GetPeerInfo),
        };
        match res {
            Ok(resp) => resp,
            Err(err) => RpcResponse::Error(err.to_string()),
        }
    }};
}

#[doc(hidden)]
pub mod __private {
    pub use jio_rpc_core::RpcApi;
    pub use jio_rpc_core::model::{RpcRequest, RpcResponse};
}
