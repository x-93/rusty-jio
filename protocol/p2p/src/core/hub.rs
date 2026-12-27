use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};

use jio_utils::channel::{Receiver, Sender, bounded};

use crate::common::P2pError;
use crate::core::peer::Peer;
use crate::core::{P2pMessage, encode_frame};

/// Outbound frame delivered over a peer writer channel.
#[derive(Clone, Debug)]
pub enum HubFrame {
    /// Unencoded message (typically a direct reply to one peer).
    Message(Box<P2pMessage>),
    /// Pre-serialized length-prefixed frame shared zero-copy across broadcast recipients.
    Encoded(Arc<[u8]>),
}

#[derive(Debug)]
enum PeerSink {
    Frames(Sender<HubFrame>),
    Legacy(Sender<P2pMessage>),
}

impl PeerSink {
    fn close(&self) {
        match self {
            Self::Frames(tx) => tx.close(),
            Self::Legacy(tx) => tx.close(),
        }
    }
}

/// Routes outbound P2P messages and zero-copy pre-serialized frames to connected peer channels.
#[derive(Debug)]
pub struct Hub {
    peers: RwLock<HashMap<SocketAddr, (Peer, PeerSink)>>,
    channel_capacity: usize,
}

impl Hub {
    pub fn new(channel_capacity: usize) -> Self {
        Self {
            peers: RwLock::new(HashMap::new()),
            channel_capacity: channel_capacity.max(16),
        }
    }

    pub fn register_peer(&self, peer: Peer) -> Result<Receiver<P2pMessage>, P2pError> {
        let (_, rx) = self.register_peer_channel(peer)?;
        Ok(rx)
    }

    pub fn register_peer_channel(
        &self,
        peer: Peer,
    ) -> Result<(Sender<P2pMessage>, Receiver<P2pMessage>), P2pError> {
        let (tx, rx) = bounded(self.channel_capacity);
        let mut peers = self.peers.write().map_err(|_| P2pError::LockPoisoned)?;
        if let Some((_, prev_sink)) =
            peers.insert(peer.addr, (peer, PeerSink::Legacy(tx.clone())))
        {
            prev_sink.close();
        }
        Ok((tx, rx))
    }

    /// Registers a peer backed by zero-copy [`HubFrame`] channels.
    pub fn register_peer_frames(
        &self,
        peer: Peer,
    ) -> Result<(Sender<HubFrame>, Receiver<HubFrame>), P2pError> {
        let (tx, rx) = bounded(self.channel_capacity);
        let mut peers = self.peers.write().map_err(|_| P2pError::LockPoisoned)?;
        if let Some((_, prev_sink)) =
            peers.insert(peer.addr, (peer, PeerSink::Frames(tx.clone())))
        {
            prev_sink.close();
        }
        Ok((tx, rx))
    }

    pub fn unregister_peer(&self, addr: SocketAddr) {
        if let Ok(mut peers) = self.peers.write() {
            if let Some((_, sink)) = peers.remove(&addr) {
                sink.close();
            }
        }
    }

    pub fn peer_count(&self) -> usize {
        self.peers.read().map(|p| p.len()).unwrap_or(0)
    }

    pub fn send_to(&self, addr: SocketAddr, msg: P2pMessage) -> Result<bool, P2pError> {
        let peers = self.peers.read().map_err(|_| P2pError::LockPoisoned)?;
        match peers.get(&addr) {
            Some((_, PeerSink::Frames(tx))) => {
                Ok(tx.try_send(HubFrame::Message(Box::new(msg))).is_ok())
            }
            Some((_, PeerSink::Legacy(tx))) => Ok(tx.try_send(msg).is_ok()),
            None => Ok(false),
        }
    }

    /// Encodes `msg` once into an `Arc<[u8]>` frame and fans it out to all connected peers
    /// (except `exclude`) using O(1) `Arc::clone` for frame-channel peers.
    pub fn broadcast(&self, msg: &P2pMessage, exclude: Option<SocketAddr>) -> usize {
        let Ok(encoded_vec) = encode_frame(msg) else {
            return 0;
        };
        let encoded: Arc<[u8]> = Arc::from(encoded_vec);
        let Ok(peers) = self.peers.read() else {
            return 0;
        };
        let mut sent = 0usize;
        for (addr, (_, sink)) in peers.iter() {
            if Some(*addr) == exclude {
                continue;
            }
            let ok = match sink {
                PeerSink::Frames(tx) => tx
                    .try_send(HubFrame::Encoded(Arc::clone(&encoded)))
                    .is_ok(),
                PeerSink::Legacy(tx) => tx.try_send(msg.clone()).is_ok(),
            };
            if ok {
                sent += 1;
            }
        }
        sent
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.peers
            .read()
            .map(|p| p.values().map(|(peer, _)| peer.clone()).collect())
            .unwrap_or_default()
    }
}
