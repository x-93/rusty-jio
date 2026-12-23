//! Store mapping historical pruning point indices to block hashes.

use std::sync::Arc;

use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

#[derive(Debug)]
pub struct DbPastPruningPointsStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbPastPruningPointsStore<S> {
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::PastPruningPoints.into(),
                policy,
            ),
        }
    }

    pub fn insert(&self, index: u64, hash: Hash) -> Result<(), DbError> {
        self.access
            .write(&index.to_le_bytes(), &encode_borsh(&hash)?)
    }

    pub fn get(&self, index: u64) -> Result<Option<Hash>, DbError> {
        let Some(raw) = self.access.read(&index.to_le_bytes())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
