pub mod adaptor;
pub mod compact;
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

use crate::common::{
    MAX_ADDRESSES_PER_MSG, MAX_ANTICONE_HASHES, MAX_BLOCK_LOCATOR_HASHES,
    MAX_COMPACT_MISSING_INDEXES, MAX_COMPACT_PREFILLED, MAX_COMPACT_SHORT_IDS,
    MAX_HEADERS_PER_MSG, MAX_INV_TX_IDS, MAX_NETWORK_NAME_BYTES, MAX_P2P_FRAME_BYTES,
    MAX_PARENTS_LEVELS_PER_HEADER, MAX_PARENTS_PER_LEVEL, MAX_REQUEST_TX_IDS,
    MAX_SCRIPT_BYTES_PER_MSG, MAX_TX_INPUTS_PER_MSG, MAX_TX_OUTPUTS_PER_MSG, MAX_TX_PAYLOAD_BYTES,
    MAX_TX_PER_BLOCK_MSG, MAX_USER_AGENT_BYTES, MAX_UTXO_CHUNK_ENTRIES, NetAddress, P2pError,
    ProtocolVersion,
};
use crate::core::compact::{CompactBlock, CompactBlockTxns, RequestCompactBlockTxns};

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
    CompactBlock(CompactBlock),
    RequestCompactBlockTxns(RequestCompactBlockTxns),
    CompactBlockTxns(CompactBlockTxns),
}

fn validate_header_bounds(header: &Header) -> Result<(), P2pError> {
    if header.parents_by_level.len() > MAX_PARENTS_LEVELS_PER_HEADER {
        return Err(P2pError::MessageBoundExceeded {
            field: "header.parents_by_level",
            len: header.parents_by_level.len(),
            max: MAX_PARENTS_LEVELS_PER_HEADER,
        });
    }
    for level in &header.parents_by_level {
        if level.len() > MAX_PARENTS_PER_LEVEL {
            return Err(P2pError::MessageBoundExceeded {
                field: "header.parents_by_level[]",
                len: level.len(),
                max: MAX_PARENTS_PER_LEVEL,
            });
        }
    }
    Ok(())
}

fn validate_tx_bounds(tx: &Transaction) -> Result<(), P2pError> {
    if tx.inputs.len() > MAX_TX_INPUTS_PER_MSG {
        return Err(P2pError::MessageBoundExceeded {
            field: "tx.inputs",
            len: tx.inputs.len(),
            max: MAX_TX_INPUTS_PER_MSG,
        });
    }
    for input in &tx.inputs {
        if input.signature_script.len() > MAX_SCRIPT_BYTES_PER_MSG {
            return Err(P2pError::MessageBoundExceeded {
                field: "tx.inputs[].signature_script",
                len: input.signature_script.len(),
                max: MAX_SCRIPT_BYTES_PER_MSG,
            });
        }
    }
    if tx.outputs.len() > MAX_TX_OUTPUTS_PER_MSG {
        return Err(P2pError::MessageBoundExceeded {
            field: "tx.outputs",
            len: tx.outputs.len(),
            max: MAX_TX_OUTPUTS_PER_MSG,
        });
    }
    for output in &tx.outputs {
        let script_len = output.script_public_key.script().len();
        if script_len > MAX_SCRIPT_BYTES_PER_MSG {
            return Err(P2pError::MessageBoundExceeded {
                field: "tx.outputs[].script_public_key",
                len: script_len,
                max: MAX_SCRIPT_BYTES_PER_MSG,
            });
        }
    }
    if tx.payload.len() > MAX_TX_PAYLOAD_BYTES {
        return Err(P2pError::MessageBoundExceeded {
            field: "tx.payload",
            len: tx.payload.len(),
            max: MAX_TX_PAYLOAD_BYTES,
        });
    }
    Ok(())
}

fn validate_block_bounds(block: &Block) -> Result<(), P2pError> {
    validate_header_bounds(&block.header)?;
    if block.transactions.len() > MAX_TX_PER_BLOCK_MSG {
        return Err(P2pError::MessageBoundExceeded {
            field: "block.transactions",
            len: block.transactions.len(),
            max: MAX_TX_PER_BLOCK_MSG,
        });
    }
    for tx in &block.transactions {
        validate_tx_bounds(tx)?;
    }
    Ok(())
}

/// Validates per-message vector, subfield, and string length bounds to prevent memory/CPU DoS.
pub fn validate_message_bounds(msg: &P2pMessage) -> Result<(), P2pError> {
    match msg {
        P2pMessage::Version(v) => {
            if v.network.len() > MAX_NETWORK_NAME_BYTES {
                return Err(P2pError::MessageBoundExceeded {
                    field: "version.network",
                    len: v.network.len(),
                    max: MAX_NETWORK_NAME_BYTES,
                });
            }
            if v.user_agent.len() > MAX_USER_AGENT_BYTES {
                return Err(P2pError::MessageBoundExceeded {
                    field: "version.user_agent",
                    len: v.user_agent.len(),
                    max: MAX_USER_AGENT_BYTES,
                });
            }
        }
        P2pMessage::Addresses(addrs) if addrs.len() > MAX_ADDRESSES_PER_MSG => {
            return Err(P2pError::MessageBoundExceeded {
                field: "addresses",
                len: addrs.len(),
                max: MAX_ADDRESSES_PER_MSG,
            });
        }
        P2pMessage::Block(block) => validate_block_bounds(block)?,
        P2pMessage::Transaction(tx) => validate_tx_bounds(tx)?,
        P2pMessage::InvTransactions { ids } if ids.len() > MAX_INV_TX_IDS => {
            return Err(P2pError::MessageBoundExceeded {
                field: "inv_transactions.ids",
                len: ids.len(),
                max: MAX_INV_TX_IDS,
            });
        }
        P2pMessage::RequestTransactions { ids } if ids.len() > MAX_REQUEST_TX_IDS => {
            return Err(P2pError::MessageBoundExceeded {
                field: "request_transactions.ids",
                len: ids.len(),
                max: MAX_REQUEST_TX_IDS,
            });
        }
        P2pMessage::Headers(headers) => {
            if headers.len() > MAX_HEADERS_PER_MSG {
                return Err(P2pError::MessageBoundExceeded {
                    field: "headers",
                    len: headers.len(),
                    max: MAX_HEADERS_PER_MSG,
                });
            }
            for header in headers {
                validate_header_bounds(header)?;
            }
        }
        P2pMessage::BlockLocator(hashes) if hashes.len() > MAX_BLOCK_LOCATOR_HASHES => {
            return Err(P2pError::MessageBoundExceeded {
                field: "block_locator",
                len: hashes.len(),
                max: MAX_BLOCK_LOCATOR_HASHES,
            });
        }
        P2pMessage::PruningPointAndAnticone { anticone, .. }
            if anticone.len() > MAX_ANTICONE_HASHES =>
        {
            return Err(P2pError::MessageBoundExceeded {
                field: "pruning_point_and_anticone.anticone",
                len: anticone.len(),
                max: MAX_ANTICONE_HASHES,
            });
        }
        P2pMessage::PruningPointUtxoChunk {
            snapshot: Some(snap),
            ..
        } if snap.slots.len() > MAX_UTXO_CHUNK_ENTRIES => {
            return Err(P2pError::MessageBoundExceeded {
                field: "pruning_point_utxo_chunk.slots",
                len: snap.slots.len(),
                max: MAX_UTXO_CHUNK_ENTRIES,
            });
        }
        P2pMessage::CompactBlock(cb) => {
            validate_header_bounds(&cb.header)?;
            if cb.short_ids.len() > MAX_COMPACT_SHORT_IDS {
                return Err(P2pError::MessageBoundExceeded {
                    field: "compact_block.short_ids",
                    len: cb.short_ids.len(),
                    max: MAX_COMPACT_SHORT_IDS,
                });
            }
            if cb.prefilled_txs.len() > MAX_COMPACT_PREFILLED {
                return Err(P2pError::MessageBoundExceeded {
                    field: "compact_block.prefilled_txs",
                    len: cb.prefilled_txs.len(),
                    max: MAX_COMPACT_PREFILLED,
                });
            }
            let total_txs = cb.short_ids.len().saturating_add(cb.prefilled_txs.len());
            if total_txs > MAX_TX_PER_BLOCK_MSG {
                return Err(P2pError::MessageBoundExceeded {
                    field: "compact_block.total_txs",
                    len: total_txs,
                    max: MAX_TX_PER_BLOCK_MSG,
                });
            }
            for pf in &cb.prefilled_txs {
                validate_tx_bounds(&pf.tx)?;
            }
        }
        P2pMessage::RequestCompactBlockTxns(req)
            if req.missing_indexes.len() > MAX_COMPACT_MISSING_INDEXES =>
        {
            return Err(P2pError::MessageBoundExceeded {
                field: "request_compact_block_txns.missing_indexes",
                len: req.missing_indexes.len(),
                max: MAX_COMPACT_MISSING_INDEXES,
            });
        }
        P2pMessage::CompactBlockTxns(resp) => {
            if resp.txs.len() > MAX_COMPACT_MISSING_INDEXES {
                return Err(P2pError::MessageBoundExceeded {
                    field: "compact_block_txns.txs",
                    len: resp.txs.len(),
                    max: MAX_COMPACT_MISSING_INDEXES,
                });
            }
            for tx in &resp.txs {
                validate_tx_bounds(tx)?;
            }
        }
        _ => {}
    }
    Ok(())
}

struct BoundedBuffer {
    buf: Vec<u8>,
    max_len: usize,
}

impl BoundedBuffer {
    fn new(max_len: usize) -> Self {
        Self {
            buf: Vec::new(),
            max_len,
        }
    }
}

impl Write for BoundedBuffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let next = self.buf.len().saturating_add(data.len());
        if next > self.max_len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "frame exceeds maximum size",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Encodes a [`P2pMessage`] into a length-prefixed Borsh wire frame, validating bounds
/// and enforcing [`MAX_P2P_FRAME_BYTES`] during serialization to avoid unbounded allocation.
pub fn encode_frame(msg: &P2pMessage) -> Result<Vec<u8>, P2pError> {
    validate_message_bounds(msg)?;
    let mut bounded = BoundedBuffer::new(MAX_P2P_FRAME_BYTES.saturating_add(4));
    bounded.buf.extend_from_slice(&[0u8; 4]);
    borsh::to_writer(&mut bounded, msg).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidData {
            P2pError::FrameTooLarge(MAX_P2P_FRAME_BYTES.saturating_add(1))
        } else {
            P2pError::Serialization(e.to_string())
        }
    })?;
    let payload_len = bounded.buf.len().saturating_sub(4);
    if payload_len > MAX_P2P_FRAME_BYTES {
        return Err(P2pError::FrameTooLarge(payload_len));
    }
    let len = u32::try_from(payload_len).map_err(|_| P2pError::FrameTooLarge(payload_len))?;
    bounded.buf[..4].copy_from_slice(&len.to_le_bytes());
    Ok(bounded.buf)
}

/// Writes a length-prefixed Borsh frame to `writer`, validating bounds and enforcing
/// [`MAX_P2P_FRAME_BYTES`] during serialization to avoid unbounded pre-allocation.
pub fn write_frame<W: Write>(writer: &mut W, msg: &P2pMessage) -> Result<(), P2pError> {
    let frame = encode_frame(msg)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

const INITIAL_FRAME_CAP: usize = 64 * 1024;

/// Reads a length-prefixed Borsh frame from `reader`, enforcing `max_bytes`
/// without pre-allocating the full declared length before payload bytes arrive,
/// and validating per-message vector/string bounds after decoding.
pub fn read_frame_with_limit<R: Read>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<P2pMessage, P2pError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > max_bytes {
        return Err(P2pError::FrameTooLarge(len));
    }
    let mut buf = Vec::with_capacity(len.min(INITIAL_FRAME_CAP).min(max_bytes));
    let read = reader.by_ref().take(len as u64).read_to_end(&mut buf)?;
    if read != len {
        return Err(P2pError::Io(std::io::Error::from(
            std::io::ErrorKind::UnexpectedEof,
        )));
    }
    let msg: P2pMessage =
        borsh::from_slice(&buf).map_err(|e| P2pError::Serialization(e.to_string()))?;
    validate_message_bounds(&msg)?;
    Ok(msg)
}

/// Reads a length-prefixed Borsh frame from `reader`, enforcing [`MAX_P2P_FRAME_BYTES`].
pub fn read_frame<R: Read>(reader: &mut R) -> Result<P2pMessage, P2pError> {
    read_frame_with_limit(reader, MAX_P2P_FRAME_BYTES)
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

    #[test]
    fn oversized_vectors_and_strings_are_rejected() {
        let req_txs = P2pMessage::RequestTransactions {
            ids: vec![Hash::ZERO; MAX_REQUEST_TX_IDS + 1],
        };
        assert!(matches!(
            write_frame(&mut Vec::new(), &req_txs),
            Err(P2pError::MessageBoundExceeded {
                field: "request_transactions.ids",
                ..
            })
        ));

        let inv_txs = P2pMessage::InvTransactions {
            ids: vec![Hash::ZERO; MAX_INV_TX_IDS + 1],
        };
        assert!(matches!(
            validate_message_bounds(&inv_txs),
            Err(P2pError::MessageBoundExceeded {
                field: "inv_transactions.ids",
                ..
            })
        ));

        let addrs = P2pMessage::Addresses(vec![
            NetAddress {
                ip: [0u8; 16],
                is_v4: true,
                port: 16111,
                timestamp_ms: 0,
            };
            MAX_ADDRESSES_PER_MSG + 1
        ]);
        assert!(matches!(
            validate_message_bounds(&addrs),
            Err(P2pError::MessageBoundExceeded {
                field: "addresses",
                ..
            })
        ));

        let bad_ua = P2pMessage::Version(VersionMessage {
            protocol_version: ProtocolVersion::V6,
            services: 1,
            timestamp_ms: 0,
            network: "jio-devnet".to_string(),
            user_agent: "a".repeat(MAX_USER_AGENT_BYTES + 1),
            disable_relay_tx: false,
            subnetwork_id: None,
        });
        assert!(matches!(
            validate_message_bounds(&bad_ua),
            Err(P2pError::MessageBoundExceeded {
                field: "version.user_agent",
                ..
            })
        ));

        // Simulate a peer bypassing write_frame and putting an oversized RequestTransactions on wire.
        let raw_payload = borsh::to_vec(&req_txs).unwrap();
        let mut wire = Vec::with_capacity(4 + raw_payload.len());
        wire.extend_from_slice(&(raw_payload.len() as u32).to_le_bytes());
        wire.extend_from_slice(&raw_payload);
        assert!(matches!(
            read_frame(&mut Cursor::new(wire)),
            Err(P2pError::MessageBoundExceeded {
                field: "request_transactions.ids",
                ..
            })
        ));
    }

    #[test]
    fn truncated_borsh_payload_is_rejected() {
        let mut wire = Vec::new();
        wire.extend_from_slice(&4u32.to_le_bytes());
        wire.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]);
        assert!(matches!(
            read_frame(&mut Cursor::new(wire)),
            Err(P2pError::Serialization(_))
        ));
    }

    #[test]
    fn subfield_bounds_reject_oversized_block_tx_header_and_compact() {
        use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
        use jio_consensus_core::subnets::SubnetworkId;
        use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
        use jio_consensus_core::tx::{TransactionInput, TransactionOutpoint, TransactionOutput};

        let sample_tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(1), 0),
                Vec::new(),
                0,
                1,
            )],
            vec![TransactionOutput::new(
                1000,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let valid_header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::from_u64_word(1)]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            1,
            1.into(),
            1,
            Hash::ZERO,
        );

        // Oversized script in Transaction
        let mut oversized_script_tx = sample_tx.clone();
        oversized_script_tx.inputs[0].signature_script = vec![0u8; MAX_SCRIPT_BYTES_PER_MSG + 1];
        assert!(matches!(
            validate_message_bounds(&P2pMessage::Transaction(oversized_script_tx)),
            Err(P2pError::MessageBoundExceeded {
                field: "tx.inputs[].signature_script",
                ..
            })
        ));

        // Oversized Block transactions count
        let oversized_block = Block::new(
            valid_header.clone(),
            vec![sample_tx.clone(); MAX_TX_PER_BLOCK_MSG + 1],
        );
        assert!(matches!(
            validate_message_bounds(&P2pMessage::Block(oversized_block)),
            Err(P2pError::MessageBoundExceeded {
                field: "block.transactions",
                ..
            })
        ));

        // Oversized Headers[i].parents_by_level
        let mut bad_header = valid_header.clone();
        bad_header.parents_by_level = vec![vec![Hash::ZERO]; MAX_PARENTS_LEVELS_PER_HEADER + 1];
        assert!(matches!(
            validate_message_bounds(&P2pMessage::Headers(vec![bad_header])),
            Err(P2pError::MessageBoundExceeded {
                field: "header.parents_by_level",
                ..
            })
        ));

        // Oversized CompactBlock short_ids
        let bad_cb = CompactBlock {
            header: valid_header,
            nonce: 42,
            short_ids: vec![[0u8; 6]; MAX_COMPACT_SHORT_IDS + 1],
            prefilled_txs: Vec::new(),
        };
        assert!(matches!(
            validate_message_bounds(&P2pMessage::CompactBlock(bad_cb)),
            Err(P2pError::MessageBoundExceeded {
                field: "compact_block.short_ids",
                ..
            })
        ));

        // Oversized PruningPointUtxoChunk slots
        let bad_chunk = P2pMessage::PruningPointUtxoChunk {
            snapshot: Some(QuHashSnapshot {
                head_hash: Hash::ZERO,
                head_seq: 0,
                slots: vec![
                    jio_consensus_core::quhash::QueueSlot {
                        seq: 0,
                        digest: Hash::ZERO,
                        live: false,
                    };
                    MAX_UTXO_CHUNK_ENTRIES + 1
                ],
            }),
            is_final: true,
        };
        assert!(matches!(
            validate_message_bounds(&bad_chunk),
            Err(P2pError::MessageBoundExceeded {
                field: "pruning_point_utxo_chunk.slots",
                ..
            })
        ));
    }
}
