//! Store for non-DAA mergeset blocks excluded from DAA window calculations.

use std::sync::Arc;

use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

#[derive(Debug)]
pub struct DbDaaStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbDaaStore<S> {
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::NonDaaMergeset.into(),
                policy,
            ),
        }
    }

    pub fn insert(&self, block_hash: Hash, non_daa: &[Hash]) -> Result<(), DbError> {
        let vec = non_daa.to_vec();
        self.access.write(block_hash.as_ref(), &encode_borsh(&vec)?)
    }

    pub fn get(&self, block_hash: Hash) -> Result<Option<Vec<Hash>>, DbError> {
        let Some(raw) = self.access.read(block_hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
