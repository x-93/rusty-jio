//! Peer-to-peer wire framing, handshake, hub, and router for `rusty-jio`.

pub mod common;
pub mod core;
pub mod handshake;
pub mod protocol;
pub mod relay;

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use crate::common::{P2pError, ProtocolVersion};
    use crate::core::{P2pMessage, VersionMessage, read_frame, write_frame};
    use crate::handshake::{perform_initiator_handshake, perform_responder_handshake};

    fn sample_version(network: &str, version: ProtocolVersion) -> VersionMessage {
        VersionMessage {
            protocol_version: version,
            services: 1,
            timestamp_ms: 1_700_000_000_000,
            network: network.to_string(),
            user_agent: "rusty-jio/0.1".to_string(),
            disable_relay_tx: false,
            subnetwork_id: None,
        }
    }

    #[test]
    fn tcp_handshake_negotiates_version_and_exchanges_frames() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let local = sample_version("jio-devnet", ProtocolVersion::V6);
            let outcome = perform_responder_handshake(&mut stream, &local).unwrap();
            assert_eq!(outcome.negotiated_version, ProtocolVersion::V5);
            match read_frame(&mut stream).unwrap() {
                P2pMessage::Ping { nonce } => {
                    write_frame(&mut stream, &P2pMessage::Pong { nonce }).unwrap();
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        });

        let mut client = std::net::TcpStream::connect(addr).unwrap();
        let local = sample_version("jio-devnet", ProtocolVersion::V5);
        let outcome = perform_initiator_handshake(&mut client, &local).unwrap();
        assert_eq!(outcome.negotiated_version, ProtocolVersion::V5);
        write_frame(&mut client, &P2pMessage::Ping { nonce: 42 }).unwrap();
        assert!(matches!(
            read_frame(&mut client).unwrap(),
            P2pMessage::Pong { nonce: 42 }
        ));
        server.join().unwrap();
    }

    #[test]
    fn handshake_rejects_mismatched_network() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let local = sample_version("jio-mainnet", ProtocolVersion::V6);
            let err = perform_responder_handshake(&mut stream, &local).unwrap_err();
            assert!(matches!(err, P2pError::NetworkMismatch { .. }));
        });
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        let local = sample_version("jio-devnet", ProtocolVersion::V6);
        let _ = perform_initiator_handshake(&mut client, &local);
        server.join().unwrap();
    }
}
