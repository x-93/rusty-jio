//! Virtual UTXO set store implementing [`UtxoView`].

use std::sync::Arc;

use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_consensus_core::utxo::utxo_view::UtxoView;
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent virtual UTXO set store keyed by [`TransactionOutpoint`].
#[derive(Debug)]
pub struct DbUtxoSetStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbUtxoSetStore<S> {
    /// Creates a new [`DbUtxoSetStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::VirtualUtxoset.into()),
        }
    }

    /// Inserts or overwrites `entry` at `outpoint`.
    pub fn put(&self, outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Result<(), DbError> {
        self.access
            .write(&encode_borsh(outpoint)?, &encode_borsh(entry)?)
    }

    /// Removes `outpoint` from the virtual UTXO set.
    pub fn delete(&self, outpoint: &TransactionOutpoint) -> Result<(), DbError> {
        self.access.delete(&encode_borsh(outpoint)?)
    }

    /// Applies `diff` to the persisted virtual UTXO set.
    pub fn apply_diff(&self, diff: &UtxoDiff) -> Result<(), DbError> {
        for outpoint in diff.remove.keys() {
            self.delete(outpoint)?;
        }
        for (outpoint, entry) in &diff.add {
            self.put(outpoint, entry)?;
        }
        Ok(())
    }

    /// Scans all persisted `(TransactionOutpoint, UtxoEntry)` pairs from the virtual UTXO set.
    pub fn entries(&self) -> Result<Vec<(TransactionOutpoint, UtxoEntry)>, DbError> {
        let rows = self.access.scan()?;
        let mut out = Vec::with_capacity(rows.len());
        for (k, v) in rows {
            out.push((decode_borsh(&k)?, decode_borsh(&v)?));
        }
        Ok(out)
    }
}

impl<S: KeyValueStore> UtxoView for DbUtxoSetStore<S> {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        let key = encode_borsh(outpoint).ok()?;
        let raw = self.access.read(&key).ok()??;
        decode_borsh(&raw).ok()
    }
}
