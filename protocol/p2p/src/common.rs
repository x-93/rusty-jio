use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Capability flag advertised in `VersionMessage::services` for compact block relay.
pub const CAP_COMPACT_BLOCKS: u64 = 1 << 1;
/// Maximum P2P frame payload size (32 MiB) to bound memory allocation.
pub const MAX_P2P_FRAME_BYTES: usize = 32 * 1024 * 1024;
/// Maximum P2P frame payload size allowed during handshake (4 KiB).
pub const MAX_HANDSHAKE_FRAME_BYTES: usize = 4 * 1024;
/// Maximum number of headers allowed in a single `Headers` message.
pub const MAX_HEADERS_PER_MSG: usize = 2_000;
/// Maximum number of peer addresses allowed in a single `Addresses` message.
pub const MAX_ADDRESSES_PER_MSG: usize = 1_000;
/// Maximum number of transaction IDs allowed in a single `InvTransactions` message.
pub const MAX_INV_TX_IDS: usize = 10_000;
/// Maximum number of transaction IDs allowed in a single `RequestTransactions` message.
pub const MAX_REQUEST_TX_IDS: usize = 1_000;
/// Maximum UTF-8 byte length allowed for `VersionMessage::user_agent`.
pub const MAX_USER_AGENT_BYTES: usize = 256;
/// Maximum UTF-8 byte length allowed for `VersionMessage::network`.
pub const MAX_NETWORK_NAME_BYTES: usize = 64;
/// Maximum number of hashes allowed in a single `BlockLocator` message.
pub const MAX_BLOCK_LOCATOR_HASHES: usize = 128;
/// Maximum number of hashes allowed in a single `PruningPointAndAnticone` message.
pub const MAX_ANTICONE_HASHES: usize = 2_000;
/// Maximum number of transactions allowed in a single `Block` message.
pub const MAX_TX_PER_BLOCK_MSG: usize = 10_000;
/// Maximum number of inputs allowed in a single wire transaction.
pub const MAX_TX_INPUTS_PER_MSG: usize = 10_000;
/// Maximum number of outputs allowed in a single wire transaction.
pub const MAX_TX_OUTPUTS_PER_MSG: usize = 10_000;
/// Maximum script byte length allowed per input/output in a wire transaction.
pub const MAX_SCRIPT_BYTES_PER_MSG: usize = 16_384;
/// Maximum payload byte length allowed in a wire transaction.
pub const MAX_TX_PAYLOAD_BYTES: usize = 16_384;
/// Maximum number of parent levels allowed in a single wire header.
pub const MAX_PARENTS_LEVELS_PER_HEADER: usize = 64;
/// Maximum number of parent hashes allowed per level in a single wire header.
pub const MAX_PARENTS_PER_LEVEL: usize = 64;
/// Maximum number of short tx IDs allowed in a single `CompactBlock` message.
pub const MAX_COMPACT_SHORT_IDS: usize = 10_000;
/// Maximum number of prefilled transactions allowed in a single `CompactBlock` message.
pub const MAX_COMPACT_PREFILLED: usize = 10_000;
/// Maximum number of missing transaction indexes in compact-block delta messages.
pub const MAX_COMPACT_MISSING_INDEXES: usize = 10_000;
/// Maximum number of entries allowed in a single `PruningPointUtxoChunk` snapshot.
pub const MAX_UTXO_CHUNK_ENTRIES: usize = 100_000;
/// Default inbound peer cap when `P2pAdaptor` runs standalone.
pub const DEFAULT_MAX_INBOUND_PEERS: usize = 117;
/// Default steady-state socket read/write timeout in seconds.
pub const DEFAULT_IO_TIMEOUT_SECS: u64 = 30;
/// Default handshake socket read/write timeout in seconds.
pub const DEFAULT_HANDSHAKE_TIMEOUT_SECS: u64 = 10;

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
    #[error("message field `{field}` length {len} exceeds maximum {max}")]
    MessageBoundExceeded {
        field: &'static str,
        len: usize,
        max: usize,
    },
    #[error("inbound peer limit ({0}) reached")]
    InboundLimitReached(usize),
    #[error("peer {0} is banned")]
    PeerBanned(SocketAddr),
    #[error("peer {addr} exceeded misbehavior threshold with score {score}")]
    PeerMisbehaving { addr: SocketAddr, score: u32 },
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
