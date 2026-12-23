use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

use crate::common::{P2pError, ProtocolVersion};
use crate::core::hub::Hub;
use crate::core::peer::Peer;
use crate::core::router::MessageHandler;
use crate::core::{VersionMessage, read_frame, write_frame};
use crate::handshake::{perform_initiator_handshake, perform_responder_handshake};

/// Handles inbound and outbound P2P TCP handshakes and message framing loops.
pub struct ConnectionHandler {
    hub: Arc<Hub>,
    local_version: VersionMessage,
}

impl ConnectionHandler {
    pub fn new(hub: Arc<Hub>, local_version: VersionMessage) -> Self {
        Self { hub, local_version }
    }

    pub fn serve_inbound<H: MessageHandler>(
        &self,
        stream: &mut TcpStream,
        peer_addr: SocketAddr,
        handler: &H,
    ) -> Result<ProtocolVersion, P2pError> {
        let outcome = perform_responder_handshake(stream, &self.local_version)?;
        let peer = Peer::new(
            peer_addr,
            outcome.negotiated_version,
            outcome.peer_version.user_agent.clone(),
            false,
            outcome.peer_version.services,
        );
        self.hub.register_peer(peer)?;
        let res = self.drive_loop(stream, handler);
        self.hub.unregister_peer(peer_addr);
        res?;
        Ok(outcome.negotiated_version)
    }

    pub fn connect_outbound<H: MessageHandler>(
        &self,
        peer_addr: SocketAddr,
        handler: &H,
    ) -> Result<ProtocolVersion, P2pError> {
        let mut stream = TcpStream::connect(peer_addr)?;
        let outcome = perform_initiator_handshake(&mut stream, &self.local_version)?;
        let peer = Peer::new(
            peer_addr,
            outcome.negotiated_version,
            outcome.peer_version.user_agent.clone(),
            true,
            outcome.peer_version.services,
        );
        self.hub.register_peer(peer)?;
        let res = self.drive_loop(&mut stream, handler);
        self.hub.unregister_peer(peer_addr);
        res?;
        Ok(outcome.negotiated_version)
    }

    fn drive_loop<H: MessageHandler>(
        &self,
        stream: &mut TcpStream,
        handler: &H,
    ) -> Result<(), P2pError> {
        while let Ok(msg) = read_frame(stream) {
            for reply in handler.handle(msg)? {
                write_frame(stream, &reply)?;
            }
        }
        Ok(())
    }
}
