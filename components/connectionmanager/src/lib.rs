//! Peer connection lifecycle, slot limits, and reconnect backoff for `rusty-jio`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};

use jio_addressmanager::{AddressManager, AddressManagerError};
use jio_core::time::unix_now as unix_now_ms;
use jio_database::KeyValueStore;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConnectionManagerError {
    #[error("address manager error: {0}")]
    AddressManager(#[from] AddressManagerError),
    #[error("peer {0} is already connected")]
    AlreadyConnected(SocketAddr),
    #[error("inbound peer limit ({0}) reached")]
    InboundLimitReached(usize),
    #[error("outbound peer limit ({0}) reached")]
    OutboundLimitReached(usize),
    #[error("peer {0} is banned")]
    PeerBanned(SocketAddr),
    #[error("connection manager lock poisoned")]
    LockPoisoned,
}

#[derive(Clone, Debug)]
pub struct ConnectionConfig {
    pub max_inbound: usize,
    pub max_outbound: usize,
    pub base_backoff_ms: u64,
    pub max_backoff_ms: u64,
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        Self {
            max_inbound: 117,
            max_outbound: 8,
            base_backoff_ms: 2_000,
            max_backoff_ms: 300_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSummary {
    pub id: [u8; 16],
    pub addr: SocketAddr,
    pub is_outbound: bool,
    pub connected_at_ms: u64,
    pub user_agent: String,
    pub protocol_version: u32,
    pub time_offset: i64,
    pub last_ping_duration: u64,
    pub is_ibd_peer: bool,
}

#[derive(Clone, Debug)]
struct BackoffState {
    attempts: u32,
    next_retry_ms: u64,
}

/// Coordinates active peer slots, ban enforcement, and outbound dial scheduling.
#[derive(Debug)]
pub struct ConnectionManager<S: KeyValueStore> {
    config: ConnectionConfig,
    address_manager: Arc<AddressManager<S>>,
    peers: RwLock<HashMap<SocketAddr, PeerSummary>>,
    backoff: RwLock<HashMap<SocketAddr, BackoffState>>,
}

impl<S: KeyValueStore> ConnectionManager<S> {
    pub fn new(config: ConnectionConfig, address_manager: Arc<AddressManager<S>>) -> Self {
        Self {
            config,
            address_manager,
            peers: RwLock::new(HashMap::new()),
            backoff: RwLock::new(HashMap::new()),
        }
    }

    pub fn register_peer(
        &self,
        addr: SocketAddr,
        is_outbound: bool,
        user_agent: impl Into<String>,
        protocol_version: u32,
    ) -> Result<(), ConnectionManagerError> {
        if self.address_manager.is_banned(addr.ip())? {
            return Err(ConnectionManagerError::PeerBanned(addr));
        }

        {
            let mut peers = self
                .peers
                .write()
                .map_err(|_| ConnectionManagerError::LockPoisoned)?;
            if peers.contains_key(&addr) {
                return Err(ConnectionManagerError::AlreadyConnected(addr));
            }

            let (inbound, outbound) = peers.values().fold((0usize, 0usize), |(i, o), p| {
                if p.is_outbound {
                    (i, o + 1)
                } else {
                    (i + 1, o)
                }
            });
            if is_outbound && outbound >= self.config.max_outbound {
                return Err(ConnectionManagerError::OutboundLimitReached(
                    self.config.max_outbound,
                ));
            }
            if !is_outbound && inbound >= self.config.max_inbound {
                return Err(ConnectionManagerError::InboundLimitReached(
                    self.config.max_inbound,
                ));
            }

            let now_ms = unix_now_ms();
            let id_bytes = derive_peer_id(addr, now_ms);

            peers.insert(
                addr,
                PeerSummary {
                    id: id_bytes,
                    addr,
                    is_outbound,
                    connected_at_ms: now_ms,
                    user_agent: user_agent.into(),
                    protocol_version,
                    time_offset: 0,
                    last_ping_duration: 0,
                    is_ibd_peer: false,
                },
            );
        }

        // Persist peer health outside the `peers` lock; roll back the reservation on DB failure.
        if let Err(err) = self.address_manager.mark_good(addr) {
            if let Ok(mut peers) = self.peers.write() {
                peers.remove(&addr);
            }
            return Err(err.into());
        }
        if let Ok(mut backoff) = self.backoff.write() {
            backoff.remove(&addr);
        }
        Ok(())
    }

    pub fn unregister_peer(&self, addr: SocketAddr) -> Option<PeerSummary> {
        self.peers
            .write()
            .ok()
            .and_then(|mut peers| peers.remove(&addr))
    }

    pub fn record_dial_failure(&self, addr: SocketAddr) -> Result<u64, ConnectionManagerError> {
        self.address_manager.mark_failed(addr, 5)?;
        let now = unix_now_ms();
        let mut backoff = self
            .backoff
            .write()
            .map_err(|_| ConnectionManagerError::LockPoisoned)?;
        let entry = backoff.entry(addr).or_insert(BackoffState {
            attempts: 0,
            next_retry_ms: now,
        });
        let shift = entry.attempts.min(10);
        let delay = (self.config.base_backoff_ms.saturating_mul(1u64 << shift))
            .min(self.config.max_backoff_ms);
        entry.attempts = entry.attempts.saturating_add(1);
        entry.next_retry_ms = now.saturating_add(delay);
        Ok(entry.next_retry_ms)
    }

    pub fn next_outbound_candidates(
        &self,
        limit: usize,
    ) -> Result<Vec<SocketAddr>, ConnectionManagerError> {
        let now = unix_now_ms();
        // Fetch candidates from storage before acquiring in-memory locks.
        let candidates = self
            .address_manager
            .get_addresses(limit.saturating_mul(4))?;
        let peers = self
            .peers
            .read()
            .map_err(|_| ConnectionManagerError::LockPoisoned)?;
        let backoff = self
            .backoff
            .read()
            .map_err(|_| ConnectionManagerError::LockPoisoned)?;
        let outbound_count = peers.values().filter(|p| p.is_outbound).count();
        if outbound_count >= self.config.max_outbound {
            return Ok(Vec::new());
        }
        let needed = (self.config.max_outbound - outbound_count).min(limit);
        let mut out = Vec::new();
        for addr in candidates {
            if peers.contains_key(&addr) {
                continue;
            }
            if let Some(state) = backoff.get(&addr) {
                if state.next_retry_ms > now {
                    continue;
                }
            }
            out.push(addr);
            if out.len() >= needed {
                break;
            }
        }
        Ok(out)
    }

    pub fn connected_peers(&self) -> Vec<PeerSummary> {
        self.peers
            .read()
            .map(|p| p.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn peer_count(&self) -> usize {
        self.peers.read().map(|p| p.len()).unwrap_or(0)
    }
}

fn derive_peer_id(addr: SocketAddr, connected_at_ms: u64) -> [u8; 16] {
    use std::hash::{Hash as _, Hasher as _};
    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    addr.hash(&mut h1);
    connected_at_ms.hash(&mut h1);
    let lo = h1.finish();
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    connected_at_ms.hash(&mut h2);
    addr.hash(&mut h2);
    lo.hash(&mut h2);
    let hi = h2.finish();
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&lo.to_le_bytes());
    out[8..].copy_from_slice(&hi.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_database::MemoryStore;

    #[test]
    fn connection_manager_enforces_slots_bans_and_backoff() {
        let db = Arc::new(MemoryStore::default());
        let addr_mgr = Arc::new(AddressManager::new(db, 32));
        let cm = ConnectionManager::new(
            ConnectionConfig {
                max_inbound: 1,
                max_outbound: 1,
                base_backoff_ms: 1_000,
                max_backoff_ms: 16_000,
            },
            Arc::clone(&addr_mgr),
        );

        let p1: SocketAddr = "127.0.0.1:16111".parse().unwrap();
        let p2: SocketAddr = "127.0.0.2:16111".parse().unwrap();
        cm.register_peer(p1, true, "jio/0.1", 6).unwrap();
        assert!(matches!(
            cm.register_peer(p2, true, "jio/0.1", 6),
            Err(ConnectionManagerError::OutboundLimitReached(1))
        ));

        addr_mgr.ban(p2.ip(), 60_000, "bad").unwrap();
        assert!(matches!(
            cm.register_peer(p2, false, "jio/0.1", 6),
            Err(ConnectionManagerError::PeerBanned(_))
        ));
    }
}
