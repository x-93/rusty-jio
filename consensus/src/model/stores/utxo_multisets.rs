//! Block UTXO QuHash commitments store.

use std::sync::Arc;

use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Store for per-block QuHash UTXO commitments.
#[derive(Debug)]
pub struct DbUtxoMultisetsStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbUtxoMultisetsStore<S> {
    /// Creates a new [`DbUtxoMultisetsStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(store, DatabaseStorePrefixes::UtxoMultisets.into(), policy),
        }
    }

    /// Stores the QuHash `commitment` for block `hash`.
    pub fn insert(&self, hash: Hash, commitment: Hash) -> Result<(), DbError> {
        self.access
            .write(hash.as_ref(), &encode_borsh(&commitment)?)
    }

    /// Reads the QuHash commitment for block `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<Hash>, DbError> {
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
