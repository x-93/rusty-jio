//! Block transaction bodies store.

use std::sync::Arc;

use jio_consensus_core::tx::Transaction;
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent + cached store mapping block [`Hash`] -> `Vec<Transaction>`.
#[derive(Debug)]
pub struct DbBlockTransactionsStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbBlockTransactionsStore<S> {
    /// Creates a new [`DbBlockTransactionsStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::BlockTransactions.into(),
                policy,
            ),
        }
    }

    /// Stores `transactions` for block `hash`.
    pub fn insert(&self, hash: Hash, transactions: &[Transaction]) -> Result<(), DbError> {
        self.access
            .write(hash.as_ref(), &encode_borsh(&transactions.to_vec())?)
    }

    /// Reads the transaction body for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<Vec<Transaction>>, DbError> {
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Returns `true` if a transaction body is stored for `hash` without deserializing it.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.access.has(hash.as_ref())
    }

    /// Deletes the transaction body for `hash` from both disk and the in-memory LRU cache.
    pub fn delete(&self, hash: Hash) -> Result<(), DbError> {
        self.access.delete(hash.as_ref())
    }
}
