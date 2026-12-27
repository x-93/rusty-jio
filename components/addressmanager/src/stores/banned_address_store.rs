use std::net::IpAddr;
use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::registry::DatabaseStorePrefixes;
use jio_database::{DbError, KeyValueStore};

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct BanRecord {
    pub banned_until_ms: u64,
    pub reason: String,
}

fn ip_key(ip: IpAddr) -> Vec<u8> {
    let mut key = Vec::with_capacity(17);
    key.push(DatabaseStorePrefixes::BannedAddresses.into());
    match ip {
        IpAddr::V4(v4) => key.extend_from_slice(&v4.to_ipv6_mapped().octets()),
        IpAddr::V6(v6) => key.extend_from_slice(&v6.octets()),
    }
    key
}

/// Persistent store for banned peer IPs.
#[derive(Debug)]
pub struct DbBannedAddressStore<S: KeyValueStore> {
    store: Arc<S>,
}

impl<S: KeyValueStore> DbBannedAddressStore<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self { store }
    }

    pub fn ban(&self, ip: IpAddr, banned_until_ms: u64, reason: String) -> Result<(), DbError> {
        let rec = BanRecord {
            banned_until_ms,
            reason,
        };
        let bytes = borsh::to_vec(&rec).map_err(|e| DbError::Backend(e.to_string()))?;
        self.store.put(&ip_key(ip), &bytes)
    }

    pub fn unban(&self, ip: IpAddr) -> Result<(), DbError> {
        self.store.delete(&ip_key(ip))
    }

    pub fn get(&self, ip: IpAddr) -> Result<Option<BanRecord>, DbError> {
        match self.store.get(&ip_key(ip))? {
            Some(bytes) => borsh::from_slice(&bytes)
                .map(Some)
                .map_err(|e| DbError::Backend(e.to_string())),
            None => Ok(None),
        }
    }

    pub fn all(&self) -> Result<Vec<(IpAddr, BanRecord)>, DbError> {
        let prefix = [DatabaseStorePrefixes::BannedAddresses.into()];
        let rows = self.store.prefix_scan(&prefix)?;
        let mut out = Vec::with_capacity(rows.len());
        for (k, v) in rows {
            if let Some(ip) = decode_ip_key(&k) {
                let rec = borsh::from_slice(&v).map_err(|e| DbError::Backend(e.to_string()))?;
                out.push((ip, rec));
            }
        }
        Ok(out)
    }
}

fn decode_ip_key(key: &[u8]) -> Option<IpAddr> {
    if key.len() != 17 {
        return None;
    }
    let mut octets = [0u8; 16];
    octets.copy_from_slice(&key[1..17]);
    let v6 = std::net::Ipv6Addr::from(octets);
    Some(v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4))
}
