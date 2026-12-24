//! Block parent/child DAG relations store.

use std::sync::Arc;

use jio_consensus_core::blockhash::BlockHashes;
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent + cached store tracking DAG parent and child adjacency lists.
#[derive(Debug)]
pub struct DbRelationsStore<S: KeyValueStore> {
    parents: CachedDbAccess<S>,
    children: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbRelationsStore<S> {
    /// Creates a new [`DbRelationsStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            parents: CachedDbAccess::new(
                Arc::clone(&store),
                DatabaseStorePrefixes::RelationsParents.into(),
                policy,
            ),
            children: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::RelationsChildren.into(),
                policy,
            ),
        }
    }

    /// Inserts `hash` with its `parent_hashes`, updating each parent's child list.
    pub fn insert(&self, hash: Hash, parent_hashes: &[Hash]) -> Result<(), DbError> {
        self.parents
            .write(hash.as_ref(), &encode_borsh(&parent_hashes.to_vec())?)?;
        if !self.children.has(hash.as_ref())? {
            self.children
                .write(hash.as_ref(), &encode_borsh(&Vec::<Hash>::new())?)?;
        }
        for &parent in parent_hashes {
            let mut kids = self.get_children(parent)?;
            if !kids.contains(&hash) {
                kids.push(hash);
                self.children
                    .write(parent.as_ref(), &encode_borsh(&kids)?)?;
            }
        }
        Ok(())
    }

    /// Returns direct parent hashes for `hash`.
    pub fn get_parents(&self, hash: Hash) -> Result<Vec<Hash>, DbError> {
        let Some(raw) = self.parents.read(hash.as_ref())? else {
            return Ok(Vec::new());
        };
        decode_borsh(&raw)
    }

    /// Returns direct child hashes for `hash`.
    pub fn get_children(&self, hash: Hash) -> Result<Vec<Hash>, DbError> {
        let Some(raw) = self.children.read(hash.as_ref())? else {
            return Ok(Vec::new());
        };
        decode_borsh(&raw)
    }

    /// Returns `true` if `hash` is recorded in the relations store.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.parents.has(hash.as_ref())
    }
}

/// Read-only DAG relations accessor trait.
pub trait RelationsStoreReader {
    /// Returns direct parent hashes for `hash`.
    fn get_parents(&self, hash: Hash) -> Result<BlockHashes, DbError>;
}

impl<S: KeyValueStore> RelationsStoreReader for DbRelationsStore<S> {
    fn get_parents(&self, hash: Hash) -> Result<BlockHashes, DbError> {
        Ok(Arc::new(DbRelationsStore::get_parents(self, hash)?))
    }
}

impl<S: KeyValueStore> RelationsStoreReader for &DbRelationsStore<S> {
    fn get_parents(&self, hash: Hash) -> Result<BlockHashes, DbError> {
        Ok(Arc::new(DbRelationsStore::get_parents(self, hash)?))
    }
}

impl<S: KeyValueStore> RelationsStoreReader for Arc<DbRelationsStore<S>> {
    fn get_parents(&self, hash: Hash) -> Result<BlockHashes, DbError> {
        Ok(Arc::new(DbRelationsStore::get_parents(self, hash)?))
    }
}
