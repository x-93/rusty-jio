use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::coinbase::MinerData;
use serde::{Deserialize, Serialize};

pub mod block;
pub mod feerate_estimate;
pub mod mempool;
pub mod network;
pub mod peer;
pub mod tx;

pub use block::*;
pub use feerate_estimate::*;
pub use mempool::*;
pub use network::*;
pub use peer::*;
pub use tx::*;

/// Wire-serializable RPC request envelope shared by gRPC and wRPC transports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum RpcRequest {
    Ping,
    GetInfo,
    GetBlockDagInfo,
    GetBlock(GetBlockRequest),
    GetBlocks(GetBlocksRequest),
    SubmitBlock(SubmitBlockRequest),
    GetBlockTemplate(GetBlockTemplateRequest),
    SubmitTransaction(SubmitTransactionRequest),
    GetTransaction(GetTransactionRequest),
    GetBalancesByAddresses(GetBalancesByAddressesRequest),
    GetUtxosByAddresses(GetUtxosByAddressesRequest),
    GetCoinSupply,
    GetBlockReward,
    GetHalving,
    GetFeeEstimate,
    EstimateNetworkHashesPerSecond(EstimateNetworkHashesPerSecondRequest),
    GetTransactionsByAddresses(GetTransactionsByAddressesRequest),
    GetMempoolEntries(GetMempoolEntriesRequest),
    GetPeerInfo,
}

/// Wire-serializable RPC response envelope shared by gRPC and wRPC transports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum RpcResponse {
    Ping(PingResponse),
    GetInfo(GetInfoResponse),
    GetBlockDagInfo(GetBlockDagInfoResponse),
    GetBlock(GetBlockResponse),
    GetBlocks(GetBlocksResponse),
    SubmitBlock(SubmitBlockResponse),
    GetBlockTemplate(GetBlockTemplateResponse),
    SubmitTransaction(SubmitTransactionResponse),
    GetTransaction(GetTransactionResponse),
    GetBalancesByAddresses(GetBalancesByAddressesResponse),
    GetUtxosByAddresses(GetUtxosByAddressesResponse),
    GetCoinSupply(GetCoinSupplyResponse),
    GetBlockReward(GetBlockRewardResponse),
    GetHalving(GetHalvingResponse),
    GetFeeEstimate(GetFeeEstimateResponse),
    EstimateNetworkHashesPerSecond(EstimateNetworkHashesPerSecondResponse),
    GetTransactionsByAddresses(GetTransactionsByAddressesResponse),
    GetMempoolEntries(GetMempoolEntriesResponse),
    GetPeerInfo(GetPeerInfoResponse),
    Error(String),
}

pub fn make_coinbase_data(
    pay_address: &str,
    extra_data: Vec<u8>,
) -> Result<MinerData, crate::error::RpcError> {
    let addr = jio_addresses::Address::decode(pay_address)
        .map_err(|e| crate::error::RpcError::InvalidRequest(format!("invalid address: {e}")))?;
    let script_public_key =
        jio_consensus_core::tx::script_public_key::ScriptPublicKey::new(0, addr.payload);
    Ok(MinerData::new(script_public_key, extra_data))
}
