//! Store for the active pruning point and history root hashes.

use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

const PRUNING_KEY: &[u8] = b"pruning-point";

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PruningPointInfo {
    pub pruning_point: Hash,
    pub index: u64,
}

#[derive(Debug)]
pub struct DbPruningStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbPruningStore<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::PruningPoint.into()),
        }
    }

    pub fn set(&self, info: PruningPointInfo) -> Result<(), DbError> {
        self.access.write(PRUNING_KEY, &encode_borsh(&info)?)
    }

    pub fn get(&self) -> Result<Option<PruningPointInfo>, DbError> {
        let Some(raw) = self.access.read(PRUNING_KEY)? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
