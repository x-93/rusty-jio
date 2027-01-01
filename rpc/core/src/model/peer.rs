use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RpcPeerInfo {
    pub id: String,
    pub address: String,
    pub is_outbound: bool,
    pub user_agent: String,
    pub protocol_version: u32,
    pub time_offset: i64,
    pub last_ping_duration: u64,
    pub is_ibd_peer: bool,
    pub time_connected: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GetPeerInfoResponse {
    pub peers: Vec<RpcPeerInfo>,
}
