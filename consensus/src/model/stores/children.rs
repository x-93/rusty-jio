//! Store mapping parent block hashes to their direct child block hashes.

use std::sync::Arc;

use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

#[derive(Debug)]
pub struct DbChildrenStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbChildrenStore<S> {
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::RelationsChildren.into(),
                policy,
            ),
        }
    }

    pub fn insert_child(&self, parent: Hash, child: Hash) -> Result<(), DbError> {
        let mut children = self.get(parent)?.unwrap_or_default();
        if !children.contains(&child) {
            children.push(child);
            self.access
                .write(parent.as_ref(), &encode_borsh(&children)?)?;
        }
        Ok(())
    }

    pub fn get(&self, parent: Hash) -> Result<Option<Vec<Hash>>, DbError> {
        let Some(raw) = self.access.read(parent.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
