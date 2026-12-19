use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::registry::DatabaseStorePrefixes;
use jio_database::{DbError, KeyValueStore};
use serde::{Deserialize, Serialize};

/// Persisted peer address entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct AddressEntry {
    pub ip: [u8; 16],
    pub is_v4: bool,
    pub port: u16,
    pub last_seen_ms: u64,
    pub failed_attempts: u32,
}

impl AddressEntry {
    pub fn new(addr: SocketAddr, now_ms: u64) -> Self {
        let (ip, is_v4) = match addr.ip() {
            IpAddr::V4(v4) => (v4.to_ipv6_mapped().octets(), true),
            IpAddr::V6(v6) => (v6.octets(), false),
        };
        Self {
            ip,
            is_v4,
            port: addr.port(),
            last_seen_ms: now_ms,
            failed_attempts: 0,
        }
    }

    pub fn to_socket_addr(&self) -> SocketAddr {
        let v6 = std::net::Ipv6Addr::from(self.ip);
        let ip = if self.is_v4 {
            v6.to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6))
        } else {
            IpAddr::V6(v6)
        };
        SocketAddr::new(ip, self.port)
    }
}

fn addr_key(addr: SocketAddr) -> Vec<u8> {
    let mut key = Vec::with_capacity(1 + 18);
    key.push(DatabaseStorePrefixes::Addresses.into());
    match addr.ip() {
        IpAddr::V4(v4) => key.extend_from_slice(&v4.to_ipv6_mapped().octets()),
        IpAddr::V6(v6) => key.extend_from_slice(&v6.octets()),
    }
    key.extend_from_slice(&addr.port().to_be_bytes());
    key
}

/// Persistent store for known peer addresses.
#[derive(Debug)]
pub struct DbAddressStore<S: KeyValueStore> {
    store: Arc<S>,
}

impl<S: KeyValueStore> DbAddressStore<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self { store }
    }

    pub fn upsert(&self, entry: &AddressEntry) -> Result<(), DbError> {
        let key = addr_key(entry.to_socket_addr());
        let bytes = borsh::to_vec(entry).map_err(|e| DbError::Backend(e.to_string()))?;
        self.store.put(&key, &bytes)
    }

    pub fn get(&self, addr: SocketAddr) -> Result<Option<AddressEntry>, DbError> {
        let key = addr_key(addr);
        match self.store.get(&key)? {
            Some(bytes) => borsh::from_slice(&bytes)
                .map(Some)
                .map_err(|e| DbError::Backend(e.to_string())),
            None => Ok(None),
        }
    }

    pub fn remove(&self, addr: SocketAddr) -> Result<(), DbError> {
        self.store.delete(&addr_key(addr))
    }

    pub fn all(&self) -> Result<Vec<AddressEntry>, DbError> {
        let prefix = [u8::from(DatabaseStorePrefixes::Addresses)];
        let rows = self.store.prefix_scan(&prefix)?;
        let mut out = Vec::with_capacity(rows.len());
        for (_, val) in rows {
            out.push(borsh::from_slice(&val).map_err(|e| DbError::Backend(e.to_string()))?);
        }
        Ok(out)
    }
}
