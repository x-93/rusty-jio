use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::block::Block;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct RpcBlockVerboseData {
    pub selected_parent_hash: Hash,
    pub children_hashes: Vec<Hash>,
    pub merge_set_blues_hashes: Vec<Hash>,
    pub merge_set_reds_hashes: Vec<Hash>,
    pub is_chain_block: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockRequest {
    pub hash: Hash,
    pub include_transactions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlockResponse {
    pub block: Option<Block>,
    #[serde(default)]
    pub verbose_data: Option<RpcBlockVerboseData>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlocksRequest {
    pub low_hash: Option<Hash>,
    pub include_blocks: bool,
    pub include_transactions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetBlocksResponse {
    pub block_hashes: Vec<Hash>,
    pub blocks: Vec<GetBlockResponse>,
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
