//! Pruning UTXO set store.

use std::sync::Arc;

use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent store for UTXO entries at the active pruning point.
#[derive(Debug)]
pub struct DbPruningUtxosetStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbPruningUtxosetStore<S> {
    /// Creates a new [`DbPruningUtxosetStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::PruningUtxoset.into()),
        }
    }

    /// Inserts or updates a pruning-point UTXO entry.
    pub fn put(&self, outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Result<(), DbError> {
        self.access
            .write(&encode_borsh(outpoint)?, &encode_borsh(entry)?)
    }

    /// Removes a UTXO entry from the pruning-point UTXO set.
    pub fn delete(&self, outpoint: &TransactionOutpoint) -> Result<(), DbError> {
        self.access.delete(&encode_borsh(outpoint)?)
    }

    /// Scans all `(TransactionOutpoint, UtxoEntry)` pairs stored at the pruning point.
    pub fn entries(&self) -> Result<Vec<(TransactionOutpoint, UtxoEntry)>, DbError> {
        let rows = self.access.scan()?;
        let mut out = Vec::with_capacity(rows.len());
        for (k, v) in rows {
            out.push((decode_borsh(&k)?, decode_borsh(&v)?));
        }
        Ok(out)
    }

    /// Clears all entries in the pruning-point UTXO set store.
    pub fn clear(&self) -> Result<(), DbError> {
        let rows = self.access.scan()?;
        for (k, _) in rows {
            self.access.delete(&k)?;
        }
        Ok(())
    }
}
