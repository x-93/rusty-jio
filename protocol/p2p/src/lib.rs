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

    #[test]
    fn handshake_rejects_oversized_frame() {
        use crate::common::MAX_HANDSHAKE_FRAME_BYTES;
        use std::io::Write;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let local = sample_version("jio-devnet", ProtocolVersion::V6);
            let err = perform_responder_handshake(&mut stream, &local).unwrap_err();
            assert!(
                matches!(err, P2pError::FrameTooLarge(n) if n == MAX_HANDSHAKE_FRAME_BYTES + 1)
            );
        });
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        let oversized_len = ((MAX_HANDSHAKE_FRAME_BYTES + 1) as u32).to_le_bytes();
        client.write_all(&oversized_len).unwrap();
        client.flush().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn hub_broadcast_delivers_frame_over_loopback_tcp() {
        use crate::core::adaptor::P2pAdaptor;
        use crate::core::hub::Hub;
        use crate::core::router::MessageHandler;
        use jio_hashes::Hash;
        use std::sync::Arc;
        use std::time::Duration;

        struct EchoPing;
        impl MessageHandler for EchoPing {
            fn handle(&self, msg: P2pMessage) -> Result<Vec<P2pMessage>, P2pError> {
                match msg {
                    P2pMessage::Ping { nonce } => Ok(vec![P2pMessage::Pong { nonce }]),
                    _ => Ok(Vec::new()),
                }
            }
        }

        let hub = Arc::new(Hub::new(16));
        let local = sample_version("jio-devnet", ProtocolVersion::V6);
        let adaptor = P2pAdaptor::new(Arc::clone(&hub), local.clone());
        let addr = adaptor
            .bind_and_listen("127.0.0.1:0".parse().unwrap(), |_| EchoPing)
            .unwrap();

        let mut peer_a = std::net::TcpStream::connect(addr).unwrap();
        peer_a
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        perform_initiator_handshake(&mut peer_a, &local).unwrap();

        let mut peer_b = std::net::TcpStream::connect(addr).unwrap();
        peer_b
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        perform_initiator_handshake(&mut peer_b, &local).unwrap();

        // Wait until both peers are registered in Hub.
        for _ in 0..40 {
            if hub.peer_count() == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.peer_count(), 2);

        let expected = Hash::from_u64_word(77);
        let sent = hub.broadcast(&P2pMessage::InvRelayBlock { hash: expected }, None);
        assert_eq!(sent, 2);

        assert!(matches!(
            read_frame(&mut peer_a).unwrap(),
            P2pMessage::InvRelayBlock { hash } if hash == expected
        ));
        assert!(matches!(
            read_frame(&mut peer_b).unwrap(),
            P2pMessage::InvRelayBlock { hash } if hash == expected
        ));

        adaptor.stop();
    }
}
