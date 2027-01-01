use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcFeerateBucket {
    pub feerate: u64,
    #[serde(alias = "estimated_seconds")]
    pub estimated_seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcFeeEstimate {
    #[serde(alias = "priority_bucket")]
    pub priority_bucket: RpcFeerateBucket,
    #[serde(alias = "normal_buckets")]
    pub normal_buckets: Vec<RpcFeerateBucket>,
    #[serde(alias = "low_buckets")]
    pub low_buckets: Vec<RpcFeerateBucket>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetFeeEstimateResponse {
    pub estimate: RpcFeeEstimate,
}
