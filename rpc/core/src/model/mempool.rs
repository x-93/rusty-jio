use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::tx::Transaction;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct GetMempoolEntriesRequest {
    #[serde(default)]
    pub include_orphan_pool: bool,
    #[serde(default)]
    pub filter_transaction_pool: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcMempoolEntry {
    pub transaction_id: Hash,
    pub fee: u64,
    pub mass: u64,
    pub transaction: Transaction,
    #[serde(default)]
    pub is_orphan: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetMempoolEntriesResponse {
    pub entries: Vec<RpcMempoolEntry>,
}
