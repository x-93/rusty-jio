use std::io::{ErrorKind, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use jio_utils::channel::{Receiver, Sender};

use crate::common::{
    DEFAULT_HANDSHAKE_TIMEOUT_SECS, DEFAULT_IO_TIMEOUT_SECS, P2pError, ProtocolVersion,
};
use crate::core::hub::{Hub, HubFrame};
use crate::core::peer::{PENALTY_MALFORMED_FRAME, PENALTY_MESSAGE_BOUNDS, Peer, PeerScorer};
use crate::core::router::MessageHandler;
use crate::core::{VersionMessage, read_frame, write_frame};
use crate::handshake::{perform_initiator_handshake, perform_responder_handshake};

/// Handles inbound and outbound P2P TCP handshakes, message framing, and outbound writer loops.
pub struct ConnectionHandler {
    hub: Arc<Hub>,
    local_version: VersionMessage,
    scorer: Arc<PeerScorer>,
    handshake_timeout: Duration,
    io_timeout: Duration,
}

impl ConnectionHandler {
    pub fn new(hub: Arc<Hub>, local_version: VersionMessage) -> Self {
        Self::with_scorer(hub, local_version, Arc::new(PeerScorer::default()))
    }

    pub fn with_scorer(
        hub: Arc<Hub>,
        local_version: VersionMessage,
        scorer: Arc<PeerScorer>,
    ) -> Self {
        Self {
            hub,
            local_version,
            scorer,
            handshake_timeout: Duration::from_secs(DEFAULT_HANDSHAKE_TIMEOUT_SECS),
            io_timeout: Duration::from_secs(DEFAULT_IO_TIMEOUT_SECS),
        }
    }

    pub fn scorer(&self) -> &Arc<PeerScorer> {
        &self.scorer
    }

    pub fn serve_inbound<H: MessageHandler>(
        &self,
        stream: &mut TcpStream,
        peer_addr: SocketAddr,
        handler: &H,
    ) -> Result<ProtocolVersion, P2pError> {
        set_stream_timeouts(stream, self.handshake_timeout)?;
        let outcome = match perform_responder_handshake(stream, &self.local_version) {
            Ok(out) => out,
            Err(err) => {
                self.record_wire_error(peer_addr, &err);
                return Err(err);
            }
        };
        set_stream_timeouts(stream, self.io_timeout)?;
        let peer = Peer::new(
            peer_addr,
            outcome.negotiated_version,
            outcome.peer_version.user_agent.clone(),
            false,
            outcome.peer_version.services,
        );
        self.drive_peer(stream, peer, handler)?;
        Ok(outcome.negotiated_version)
    }

    pub fn connect_outbound<H: MessageHandler>(
        &self,
        peer_addr: SocketAddr,
        handler: &H,
    ) -> Result<ProtocolVersion, P2pError> {
        let mut stream = TcpStream::connect_timeout(&peer_addr, self.handshake_timeout)?;
        set_stream_timeouts(&stream, self.handshake_timeout)?;
        let outcome = match perform_initiator_handshake(&mut stream, &self.local_version) {
            Ok(out) => out,
            Err(err) => {
                self.record_wire_error(peer_addr, &err);
                return Err(err);
            }
        };
        set_stream_timeouts(&stream, self.io_timeout)?;
        let peer = Peer::new(
            peer_addr,
            outcome.negotiated_version,
            outcome.peer_version.user_agent.clone(),
            true,
            outcome.peer_version.services,
        );
        self.drive_peer(&mut stream, peer, handler)?;
        Ok(outcome.negotiated_version)
    }

    fn drive_peer<H: MessageHandler>(
        &self,
        stream: &mut TcpStream,
        peer: Peer,
        handler: &H,
    ) -> Result<(), P2pError> {
        let peer_addr = peer.addr;
        let (tx, rx) = self.hub.register_peer_frames(peer)?;
        let writer_stream = match stream.try_clone() {
            Ok(s) => s,
            Err(err) => {
                tx.close();
                self.hub.unregister_peer(peer_addr);
                return Err(err.into());
            }
        };
        let writer_handle = spawn_writer_thread(
            writer_stream,
            peer_addr,
            rx,
            tx.clone(),
            Arc::clone(&self.hub),
        );

        let res = self.drive_read_loop(stream, peer_addr, &tx, handler);

        tx.close();
        self.hub.unregister_peer(peer_addr);
        let _ = writer_handle.join();
        res
    }

    fn drive_read_loop<H: MessageHandler>(
        &self,
        stream: &mut TcpStream,
        peer_addr: SocketAddr,
        tx: &Sender<HubFrame>,
        handler: &H,
    ) -> Result<(), P2pError> {
        loop {
            let msg = match read_frame(stream) {
                Ok(m) => m,
                Err(P2pError::Io(ref io_err))
                    if matches!(
                        io_err.kind(),
                        ErrorKind::UnexpectedEof
                            | ErrorKind::ConnectionReset
                            | ErrorKind::BrokenPipe
                    ) =>
                {
                    return Ok(());
                }
                Err(err) => {
                    self.record_wire_error(peer_addr, &err);
                    return Err(err);
                }
            };
            for reply in handler.handle(msg)? {
                // Non-blocking send so a stalled peer whose outbound buffer is full
                // disconnects cleanly instead of pinning this reader thread for io_timeout.
                if tx.try_send(HubFrame::Message(Box::new(reply))).is_err() {
                    return Ok(());
                }
            }
        }
    }

    fn record_wire_error(&self, peer_addr: SocketAddr, err: &P2pError) {
        match err {
            P2pError::FrameTooLarge(_) | P2pError::Serialization(_) => {
                self.scorer
                    .record_penalty(peer_addr, PENALTY_MALFORMED_FRAME);
            }
            P2pError::MessageBoundExceeded { .. } => {
                self.scorer
                    .record_penalty(peer_addr, PENALTY_MESSAGE_BOUNDS);
            }
            _ => {}
        }
    }
}

fn set_stream_timeouts(stream: &TcpStream, timeout: Duration) -> Result<(), P2pError> {
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(())
}

fn spawn_writer_thread(
    mut stream: TcpStream,
    peer_addr: SocketAddr,
    rx: Receiver<HubFrame>,
    tx: Sender<HubFrame>,
    hub: Arc<Hub>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        while let Ok(frame) = rx.recv() {
            let write_res = match frame {
                HubFrame::Encoded(bytes) => stream
                    .write_all(&bytes)
                    .and_then(|()| stream.flush())
                    .map_err(P2pError::Io),
                HubFrame::Message(msg) => write_frame(&mut stream, &msg),
            };
            if write_res.is_err() {
                tx.close();
                hub.unregister_peer(peer_addr);
                break;
            }
        }
    })
}
