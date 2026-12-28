use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

/// Enumerates all RPC operations supported by `jiopad`.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub enum RpcApiOps {
    Ping,
    GetInfo,
    GetBlockDagInfo,
    GetBlock,
    GetBlocks,
    SubmitBlock,
    GetBlockTemplate,
    SubmitTransaction,
    GetTransaction,
    GetBalancesByAddresses,
    GetUtxosByAddresses,
    GetCoinSupply,
    GetBlockReward,
    GetHalving,
    GetFeeEstimate,
    EstimateNetworkHashesPerSecond,
    GetTransactionsByAddresses,
    GetMempoolEntries,
    GetPeerInfo,
}
