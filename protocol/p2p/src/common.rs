use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Maximum P2P frame payload size (32 MiB) to bound memory allocation.
pub const MAX_P2P_FRAME_BYTES: usize = 32 * 1024 * 1024;

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[borsh(use_discriminant = true)]
#[repr(u32)]
pub enum ProtocolVersion {
    V5 = 5,
    V6 = 6,
}

#[derive(Debug, Error)]
pub enum P2pError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("frame size {0} exceeds maximum {MAX_P2P_FRAME_BYTES}")]
    FrameTooLarge(usize),
    #[error("handshake failed: {0}")]
    Handshake(String),
    #[error("incompatible network: expected {expected}, got {got}")]
    NetworkMismatch { expected: String, got: String },
    #[error("unexpected message during {stage}")]
    UnexpectedMessage { stage: &'static str },
    #[error("lock poisoned")]
    LockPoisoned,
}

/// Wire-serializable network address with last-seen timestamp.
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
pub struct NetAddress {
    pub ip: [u8; 16],
    pub is_v4: bool,
    pub port: u16,
    pub timestamp_ms: u64,
}

impl NetAddress {
    pub fn from_socket_addr(addr: SocketAddr, timestamp_ms: u64) -> Self {
        let (ip, is_v4) = match addr.ip() {
            IpAddr::V4(v4) => (v4.to_ipv6_mapped().octets(), true),
            IpAddr::V6(v6) => (v6.octets(), false),
        };
        Self {
            ip,
            is_v4,
            port: addr.port(),
            timestamp_ms,
        }
    }

    pub fn to_socket_addr(&self) -> SocketAddr {
        let v6 = Ipv6Addr::from(self.ip);
        let ip = if self.is_v4 {
            v6.to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6))
        } else {
            IpAddr::V6(v6)
        };
        SocketAddr::new(ip, self.port)
    }
}
