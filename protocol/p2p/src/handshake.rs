use std::io::{Read, Write};

use crate::common::{MAX_HANDSHAKE_FRAME_BYTES, P2pError, ProtocolVersion};
use crate::core::{P2pMessage, VersionMessage, read_frame_with_limit, write_frame};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandshakeOutcome {
    pub peer_version: VersionMessage,
    pub negotiated_version: ProtocolVersion,
}

/// Executes the outbound initiator P2P handshake (`Version` -> `Version` -> `Verack`).
pub fn perform_initiator_handshake<S: Read + Write>(
    stream: &mut S,
    local: &VersionMessage,
) -> Result<HandshakeOutcome, P2pError> {
    write_frame(stream, &P2pMessage::Version(local.clone()))?;
    let peer_version = match read_frame_with_limit(stream, MAX_HANDSHAKE_FRAME_BYTES)? {
        P2pMessage::Version(v) => v,
        _ => {
            return Err(P2pError::UnexpectedMessage {
                stage: "initiator_wait_version",
            });
        }
    };
    if peer_version.network != local.network {
        return Err(P2pError::NetworkMismatch {
            expected: local.network.clone(),
            got: peer_version.network,
        });
    }
    write_frame(stream, &P2pMessage::Verack)?;
    match read_frame_with_limit(stream, MAX_HANDSHAKE_FRAME_BYTES)? {
        P2pMessage::Verack => {}
        _ => {
            return Err(P2pError::UnexpectedMessage {
                stage: "initiator_wait_verack",
            });
        }
    }
    let negotiated_version = local.protocol_version.min(peer_version.protocol_version);
    Ok(HandshakeOutcome {
        peer_version,
        negotiated_version,
    })
}

/// Executes the inbound responder P2P handshake (`Version` -> `Version` -> `Verack`).
pub fn perform_responder_handshake<S: Read + Write>(
    stream: &mut S,
    local: &VersionMessage,
) -> Result<HandshakeOutcome, P2pError> {
    let peer_version = match read_frame_with_limit(stream, MAX_HANDSHAKE_FRAME_BYTES)? {
        P2pMessage::Version(v) => v,
        _ => {
            return Err(P2pError::UnexpectedMessage {
                stage: "responder_wait_version",
            });
        }
    };
    if peer_version.network != local.network {
        return Err(P2pError::NetworkMismatch {
            expected: local.network.clone(),
            got: peer_version.network,
        });
    }
    write_frame(stream, &P2pMessage::Version(local.clone()))?;
    match read_frame_with_limit(stream, MAX_HANDSHAKE_FRAME_BYTES)? {
        P2pMessage::Verack => {}
        _ => {
            return Err(P2pError::UnexpectedMessage {
                stage: "responder_wait_verack",
            });
        }
    }
    write_frame(stream, &P2pMessage::Verack)?;
    let negotiated_version = local.protocol_version.min(peer_version.protocol_version);
    Ok(HandshakeOutcome {
        peer_version,
        negotiated_version,
    })
}
