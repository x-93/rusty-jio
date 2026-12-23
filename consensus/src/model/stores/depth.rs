//! Store for per-block merge-depth root and finality point hashes.

use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct BlockDepthInfo {
    pub merge_depth_root: Hash,
    pub finality_point: Hash,
}

#[derive(Debug)]
pub struct DbDepthStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbDepthStore<S> {
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(store, DatabaseStorePrefixes::BlockDepth.into(), policy),
        }
    }

    pub fn insert(&self, block_hash: Hash, info: BlockDepthInfo) -> Result<(), DbError> {
        self.access
            .write(block_hash.as_ref(), &encode_borsh(&info)?)
    }

    pub fn get(&self, block_hash: Hash) -> Result<Option<BlockDepthInfo>, DbError> {
        let Some(raw) = self.access.read(block_hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
