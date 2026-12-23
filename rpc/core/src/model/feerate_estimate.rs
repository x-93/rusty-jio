use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcFeerateBucket {
    pub feerate: u64,
    pub estimated_seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcFeeEstimate {
    pub priority_bucket: RpcFeerateBucket,
    pub normal_buckets: Vec<RpcFeerateBucket>,
    pub low_buckets: Vec<RpcFeerateBucket>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetFeeEstimateResponse {
    pub estimate: RpcFeeEstimate,
}
