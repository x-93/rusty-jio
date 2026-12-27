//! Peer address book, ban list, and port mapping for `rusty-jio`.

pub mod port_mapping_extender;
pub mod stores;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use jio_core::time::unix_now as unix_now_ms;
use jio_database::{DbError, KeyValueStore};
use thiserror::Error;

use crate::stores::address_store::{AddressEntry, DbAddressStore};
use crate::stores::banned_address_store::DbBannedAddressStore;

#[derive(Debug, Error)]
pub enum AddressManagerError {
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("address {0} is currently banned")]
    Banned(IpAddr),
}

/// Manages known peer addresses and IP bans.
#[derive(Debug)]
pub struct AddressManager<S: KeyValueStore> {
    addresses: DbAddressStore<S>,
    banned: DbBannedAddressStore<S>,
    max_addresses: usize,
}

impl<S: KeyValueStore> AddressManager<S> {
    pub fn new(store: Arc<S>, max_addresses: usize) -> Self {
        Self {
            addresses: DbAddressStore::new(Arc::clone(&store)),
            banned: DbBannedAddressStore::new(store),
            max_addresses: max_addresses.max(16),
        }
    }

    pub fn add_address(&self, addr: SocketAddr) -> Result<(), AddressManagerError> {
        let now = unix_now_ms();
        if self.is_banned_at(addr.ip(), now)? {
            return Err(AddressManagerError::Banned(addr.ip()));
        }
        let existing = self.addresses.all()?;
        if existing.len() >= self.max_addresses && self.addresses.get(addr)?.is_none() {
            if let Some(oldest) = existing.iter().min_by_key(|e| e.last_seen_ms) {
                self.addresses.remove(oldest.to_socket_addr())?;
            }
        }
        let entry = AddressEntry::new(addr, now);
        self.addresses.upsert(&entry)?;
        Ok(())
    }

    pub fn add_addresses(&self, addrs: &[SocketAddr]) -> Result<usize, AddressManagerError> {
        let mut added = 0usize;
        for &addr in addrs {
            match self.add_address(addr) {
                Ok(()) => added += 1,
                Err(AddressManagerError::Banned(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(added)
    }

    pub fn mark_good(&self, addr: SocketAddr) -> Result<(), AddressManagerError> {
        let mut entry = self
            .addresses
            .get(addr)?
            .unwrap_or_else(|| AddressEntry::new(addr, unix_now_ms()));
        entry.last_seen_ms = unix_now_ms();
        entry.failed_attempts = 0;
        self.addresses.upsert(&entry)?;
        Ok(())
    }

    pub fn mark_failed(
        &self,
        addr: SocketAddr,
        max_failures: u32,
    ) -> Result<(), AddressManagerError> {
        if let Some(mut entry) = self.addresses.get(addr)? {
            entry.failed_attempts = entry.failed_attempts.saturating_add(1);
            if entry.failed_attempts >= max_failures {
                self.addresses.remove(addr)?;
            } else {
                self.addresses.upsert(&entry)?;
            }
        }
        Ok(())
    }

    pub fn ban(
        &self,
        ip: IpAddr,
        duration_ms: u64,
        reason: impl Into<String>,
    ) -> Result<(), AddressManagerError> {
        let until = unix_now_ms().saturating_add(duration_ms);
        self.banned.ban(ip, until, reason.into())?;
        for entry in self.addresses.all()? {
            if entry.to_socket_addr().ip() == ip {
                self.addresses.remove(entry.to_socket_addr())?;
            }
        }
        Ok(())
    }

    pub fn unban(&self, ip: IpAddr) -> Result<(), AddressManagerError> {
        self.banned.unban(ip)?;
        Ok(())
    }

    pub fn is_banned(&self, ip: IpAddr) -> Result<bool, AddressManagerError> {
        self.is_banned_at(ip, unix_now_ms())
    }

    pub fn is_banned_at(&self, ip: IpAddr, now_ms: u64) -> Result<bool, AddressManagerError> {
        match self.banned.get(ip)? {
            Some(rec) if rec.banned_until_ms > now_ms => Ok(true),
            Some(_) => {
                self.banned.unban(ip)?;
                Ok(false)
            }
            None => Ok(false),
        }
    }

    pub fn get_addresses(&self, limit: usize) -> Result<Vec<SocketAddr>, AddressManagerError> {
        let now = unix_now_ms();
        let mut active_bans = std::collections::HashSet::new();
        for (ip, rec) in self.banned.all()? {
            if rec.banned_until_ms > now {
                active_bans.insert(ip);
            } else {
                self.banned.unban(ip)?;
            }
        }
        let mut entries = self.addresses.all()?;
        entries.sort_by_key(|a| std::cmp::Reverse(a.last_seen_ms));
        let mut out = Vec::with_capacity(limit.min(entries.len()));
        for entry in entries {
            let addr = entry.to_socket_addr();
            if !active_bans.contains(&addr.ip()) {
                out.push(addr);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_database::MemoryStore;

    #[test]
    fn address_manager_adds_lists_and_bans_peers() {
        let db = Arc::new(MemoryStore::default());
        let mgr = AddressManager::new(db, 64);

        let a1: SocketAddr = "127.0.0.1:16111".parse().unwrap();
        let a2: SocketAddr = "127.0.0.2:16111".parse().unwrap();
        mgr.add_address(a1).unwrap();
        mgr.add_address(a2).unwrap();
        assert_eq!(mgr.get_addresses(10).unwrap().len(), 2);

        mgr.ban(a1.ip(), 60_000, "misbehavior").unwrap();
        assert!(mgr.is_banned(a1.ip()).unwrap());
        assert!(matches!(
            mgr.add_address(a1),
            Err(AddressManagerError::Banned(_))
        ));
        assert_eq!(mgr.get_addresses(10).unwrap(), vec![a2]);
    }
}
