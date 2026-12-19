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
}
