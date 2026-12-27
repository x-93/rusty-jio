pub mod adaptor;
pub mod connection_handler;
pub mod hub;
pub mod peer;
pub mod router;

use std::io::{Read, Write};

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::block::Block;
use jio_consensus_core::header::Header;
use jio_consensus_core::quhash::QuHashSnapshot;
use jio_consensus_core::tx::Transaction;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

use crate::common::{MAX_P2P_FRAME_BYTES, NetAddress, P2pError, ProtocolVersion};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct VersionMessage {
    pub protocol_version: ProtocolVersion,
    pub services: u64,
    pub timestamp_ms: u64,
    pub network: String,
    pub user_agent: String,
    pub disable_relay_tx: bool,
    pub subnetwork_id: Option<[u8; 20]>,
}

/// Top-level P2P wire message enum (v5/v6).
#[derive(Clone, Debug, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum P2pMessage {
    Version(VersionMessage),
    Verack,
    Ping {
        nonce: u64,
    },
    Pong {
        nonce: u64,
    },
    RequestAddresses,
    Addresses(Vec<NetAddress>),
    InvRelayBlock {
        hash: Hash,
    },
    RequestBlock {
        hash: Hash,
    },
    Block(Block),
    InvTransactions {
        ids: Vec<Hash>,
    },
    RequestTransactions {
        ids: Vec<Hash>,
    },
    Transaction(Transaction),
    RequestHeaders {
        low_hash: Hash,
        high_hash: Hash,
    },
    Headers(Vec<Header>),
    RequestBlockLocator {
        high_hash: Hash,
        limit: u32,
    },
    BlockLocator(Vec<Hash>),
    RequestPruningPointAndAnticone {
        pruning_point: Hash,
    },
    PruningPointAndAnticone {
        pruning_point: Hash,
        anticone: Vec<Hash>,
    },
    RequestPruningPointUtxos {
        pruning_point: Hash,
        offset: u64,
    },
    PruningPointUtxoChunk {
        snapshot: Option<QuHashSnapshot>,
        is_final: bool,
    },
}

/// Writes a length-prefixed Borsh frame to `writer`.
pub fn write_frame<W: Write>(writer: &mut W, msg: &P2pMessage) -> Result<(), P2pError> {
    let payload = borsh::to_vec(msg).map_err(|e| P2pError::Serialization(e.to_string()))?;
    if payload.len() > MAX_P2P_FRAME_BYTES {
        return Err(P2pError::FrameTooLarge(payload.len()));
    }
    let len = u32::try_from(payload.len()).map_err(|_| P2pError::FrameTooLarge(payload.len()))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

const INITIAL_FRAME_CAP: usize = 64 * 1024;

/// Reads a length-prefixed Borsh frame from `reader`, enforcing [`MAX_P2P_FRAME_BYTES`]
/// without pre-allocating the full declared length before payload bytes arrive.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<P2pMessage, P2pError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_P2P_FRAME_BYTES {
        return Err(P2pError::FrameTooLarge(len));
    }
    let mut buf = Vec::with_capacity(len.min(INITIAL_FRAME_CAP));
    let read = reader.by_ref().take(len as u64).read_to_end(&mut buf)?;
    if read != len {
        return Err(P2pError::Io(std::io::Error::from(
            std::io::ErrorKind::UnexpectedEof,
        )));
    }
    borsh::from_slice(&buf).map_err(|e| P2pError::Serialization(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn read_frame_rejects_truncated_max_length_header_without_oom() {
        let len = (MAX_P2P_FRAME_BYTES as u32).to_le_bytes();
        let mut cursor = Cursor::new(len);
        let err = read_frame(&mut cursor).unwrap_err();
        assert!(matches!(
            err,
            P2pError::Io(ref io_err) if io_err.kind() == std::io::ErrorKind::UnexpectedEof
        ));
    }

    #[test]
    fn frame_round_trip() {
        let mut wire = Vec::new();
        write_frame(&mut wire, &P2pMessage::Ping { nonce: 99 }).unwrap();
        let msg = read_frame(&mut Cursor::new(wire)).unwrap();
        assert!(matches!(msg, P2pMessage::Ping { nonce: 99 }));
    }
}
