use std::net::SocketAddr;

use crate::common::ProtocolVersion;

/// Connected peer descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub addr: SocketAddr,
    pub protocol_version: ProtocolVersion,
    pub user_agent: String,
    pub is_outbound: bool,
    pub services: u64,
}

impl Peer {
    pub fn new(
        addr: SocketAddr,
        protocol_version: ProtocolVersion,
        user_agent: impl Into<String>,
        is_outbound: bool,
        services: u64,
    ) -> Self {
        Self {
            addr,
            protocol_version,
            user_agent: user_agent.into(),
            is_outbound,
            services,
        }
    }
}
