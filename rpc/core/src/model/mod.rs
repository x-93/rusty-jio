use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::block::Block;
use jio_consensus_core::coinbase::CoinbaseData;
use jio_consensus_core::tx::Transaction;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetInfoResponse {
    pub p2p_id: String,
    pub mempool_size: u64,
    pub server_version: String,
    pub is_utxo_indexed: bool,
    pub is_synced: bool,
    pub network_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockDagInfoResponse {
    pub network_name: String,
    pub tip_hashes: Vec<Hash>,
    pub virtual_daa_score: u64,
    pub difficulty_bits: u32,
    pub pruning_point_hash: Hash,
    pub sink: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockRequest {
    pub hash: Hash,
    pub include_transactions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockResponse {
    pub block: Option<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct SubmitBlockRequest {
    pub block: Block,
    pub allow_non_daa_blocks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct SubmitBlockResponse {
    pub accepted: bool,
    pub hash: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockTemplateRequest {
    pub pay_address: String,
    pub extra_data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockTemplateResponse {
    pub block: Block,
    pub is_synced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct SubmitTransactionRequest {
    pub transaction: Transaction,
    pub allow_orphan: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct SubmitTransactionResponse {
    pub transaction_id: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct AddressBalanceEntry {
    pub address: String,
    pub balance: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBalancesByAddressesRequest {
    pub addresses: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBalancesByAddressesResponse {
    pub entries: Vec<AddressBalanceEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcMempoolEntry {
    pub transaction_id: Hash,
    pub fee: u64,
    pub mass: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetMempoolEntriesResponse {
    pub entries: Vec<RpcMempoolEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcPeerInfo {
    pub address: String,
    pub is_outbound: bool,
    pub user_agent: String,
    pub protocol_version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetPeerInfoResponse {
    pub peers: Vec<RpcPeerInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct PingResponse {
    pub pong: bool,
}

/// Wire-serializable RPC request envelope shared by gRPC and wRPC transports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum RpcRequest {
    Ping,
    GetInfo,
    GetBlockDagInfo,
    GetBlock(GetBlockRequest),
    SubmitBlock(SubmitBlockRequest),
    GetBlockTemplate(GetBlockTemplateRequest),
    SubmitTransaction(SubmitTransactionRequest),
    GetBalancesByAddresses(GetBalancesByAddressesRequest),
    GetMempoolEntries,
    GetPeerInfo,
}

/// Wire-serializable RPC response envelope shared by gRPC and wRPC transports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum RpcResponse {
    Ping(PingResponse),
    GetInfo(GetInfoResponse),
    GetBlockDagInfo(GetBlockDagInfoResponse),
    GetBlock(GetBlockResponse),
    SubmitBlock(SubmitBlockResponse),
    GetBlockTemplate(GetBlockTemplateResponse),
    SubmitTransaction(SubmitTransactionResponse),
    GetBalancesByAddresses(GetBalancesByAddressesResponse),
    GetMempoolEntries(GetMempoolEntriesResponse),
    GetPeerInfo(GetPeerInfoResponse),
    Error(String),
}

pub fn make_coinbase_data(
    pay_address: &str,
    extra_data: Vec<u8>,
) -> Result<CoinbaseData, crate::error::RpcError> {
    let addr = jio_addresses::Address::decode(pay_address)
        .map_err(|e| crate::error::RpcError::InvalidRequest(format!("invalid address: {e}")))?;
    let script_public_key = jio_consensus_core::tx::script_public_key::ScriptPublicKey::new(
        addr.version as u16,
        addr.payload,
    );
    Ok(CoinbaseData {
        script_public_key,
        extra_data,
    })
}
