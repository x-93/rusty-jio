use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::RwLock;

use jio_utils::channel::{Receiver, Sender, bounded};

use crate::common::P2pError;
use crate::core::P2pMessage;
use crate::core::peer::Peer;

/// Routes outbound P2P messages to connected peer channels.
#[derive(Debug)]
pub struct Hub {
    peers: RwLock<HashMap<SocketAddr, (Peer, Sender<P2pMessage>)>>,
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
        let (tx, rx) = bounded(self.channel_capacity);
        let mut peers = self.peers.write().map_err(|_| P2pError::LockPoisoned)?;
        peers.insert(peer.addr, (peer, tx));
        Ok(rx)
    }

    pub fn unregister_peer(&self, addr: SocketAddr) {
        if let Ok(mut peers) = self.peers.write() {
            peers.remove(&addr);
        }
    }

    pub fn send_to(&self, addr: SocketAddr, msg: P2pMessage) -> Result<bool, P2pError> {
        let peers = self.peers.read().map_err(|_| P2pError::LockPoisoned)?;
        if let Some((_, tx)) = peers.get(&addr) {
            Ok(tx.try_send(msg).is_ok())
        } else {
            Ok(false)
        }
    }

    pub fn broadcast(&self, msg: &P2pMessage, exclude: Option<SocketAddr>) -> usize {
        let Ok(peers) = self.peers.read() else {
            return 0;
        };
        let mut sent = 0usize;
        for (addr, (_, tx)) in peers.iter() {
            if Some(*addr) == exclude {
                continue;
            }
            if tx.try_send(msg.clone()).is_ok() {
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
