//! Per-block UTXO diff store.

use std::sync::Arc;

use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent + cached store mapping block [`Hash`] -> [`UtxoDiff`].
#[derive(Debug)]
pub struct DbUtxoDiffsStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbUtxoDiffsStore<S> {
    /// Creates a new [`DbUtxoDiffsStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(store, DatabaseStorePrefixes::UtxoDiffs.into(), policy),
        }
    }

    /// Inserts `diff` for block `hash`.
    pub fn insert(&self, hash: Hash, diff: &UtxoDiff) -> Result<(), DbError> {
        self.access.write(hash.as_ref(), &encode_borsh(diff)?)
    }

    /// Reads [`UtxoDiff`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<UtxoDiff>, DbError> {
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
