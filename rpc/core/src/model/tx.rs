use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::tx::{Transaction, TransactionOutpoint};
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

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
pub struct GetTransactionRequest {
    pub transaction_id: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetTransactionResponse {
    pub transaction: Option<Transaction>,
    pub block_hash: Option<Hash>,
    pub block_daa_score: Option<u64>,
    pub is_in_mempool: bool,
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
pub struct RpcUtxoEntry {
    pub amount: u64,
    pub script_public_key: Vec<u8>,
    pub block_daa_score: u64,
    pub is_coinbase: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcUtxosByAddressesEntry {
    pub address: String,
    pub outpoint: TransactionOutpoint,
    pub utxo_entry: RpcUtxoEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetUtxosByAddressesRequest {
    pub addresses: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetUtxosByAddressesResponse {
    pub entries: Vec<RpcUtxosByAddressesEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcAddressTxEntry {
    pub address: String,
    pub transaction_id: Hash,
    pub block_hash: Hash,
    pub block_daa_score: u64,
    pub timestamp: u64,
    pub transaction: Option<Transaction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetTransactionsByAddressesRequest {
    pub addresses: Vec<String>,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetTransactionsByAddressesResponse {
    pub total_count: u64,
    pub entries: Vec<RpcAddressTxEntry>,
}
