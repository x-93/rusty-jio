//! Active DAG tips store.

use std::sync::Arc;

use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

const TIPS_KEY: &[u8] = b"tips";

/// Persistent store tracking current unreferenced DAG tip block hashes.
#[derive(Debug)]
pub struct DbTipsStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbTipsStore<S> {
    /// Creates a new [`DbTipsStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::Tips.into()),
        }
    }

    /// Returns the current tip hashes.
    pub fn get(&self) -> Result<Vec<Hash>, DbError> {
        let Some(raw) = self.access.read(TIPS_KEY)? else {
            return Ok(Vec::new());
        };
        decode_borsh(&raw)
    }

    /// Replaces the current tip set.
    pub fn set(&self, tips: &[Hash]) -> Result<(), DbError> {
        self.access.write(TIPS_KEY, &encode_borsh(&tips.to_vec())?)
    }

    /// Updates tips when `new_block` referencing `parents` is added.
    pub fn add_tip(&self, new_block: Hash, parents: &[Hash]) -> Result<Vec<Hash>, DbError> {
        let mut tips = self.get()?;
        tips.retain(|t| !parents.contains(t));
        if !tips.contains(&new_block) {
            tips.push(new_block);
        }
        self.set(&tips)?;
        Ok(tips)
    }
}
