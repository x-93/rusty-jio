//! Reachability interval tree store.

use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};
use crate::processes::reachability::interval::Interval;

const REINDEX_ROOT_KEY: &[u8] = b"reindex-root";

/// Per-block reachability tree node data.
#[derive(Debug, Clone, PartialEq, Eq, Default, BorshSerialize, BorshDeserialize)]
pub struct ReachabilityData {
    /// Selected reachability tree parent (`Hash::ZERO` for root/origin).
    pub parent: Hash,
    /// Ordered reachability tree children.
    pub children: Vec<Hash>,
    /// Assigned interval in the reachability tree (`[start, end]`).
    pub interval: Interval,
    /// Tree height from origin.
    pub height: u64,
    /// Future covering set for non-tree DAG edges.
    pub future_covering_set: Vec<Hash>,
}

/// Persistent + cached store for reachability tree nodes and reindex root.
#[derive(Debug)]
pub struct DbReachabilityStore<S: KeyValueStore> {
    nodes: CachedDbAccess<S>,
    reindex_root: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbReachabilityStore<S> {
    /// Creates a new [`DbReachabilityStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            nodes: CachedDbAccess::new(
                Arc::clone(&store),
                DatabaseStorePrefixes::Reachability.into(),
                policy,
            ),
            reindex_root: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::ReachabilityReindexRoot.into(),
                policy,
            ),
        }
    }

    /// Writes [`ReachabilityData`] for `hash`.
    pub fn insert(&self, hash: Hash, data: &ReachabilityData) -> Result<(), DbError> {
        self.nodes.write(hash.as_ref(), &encode_borsh(data)?)
    }

    /// Reads [`ReachabilityData`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<ReachabilityData>, DbError> {
        let Some(raw) = self.nodes.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Returns `true` if `hash` exists in the reachability store.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.nodes.has(hash.as_ref())
    }

    /// Updates the current reindex root hash.
    pub fn set_reindex_root(&self, root: Hash) -> Result<(), DbError> {
        self.reindex_root
            .write(REINDEX_ROOT_KEY, &encode_borsh(&root)?)
    }

    /// Reads the current reindex root hash.
    pub fn get_reindex_root(&self) -> Result<Option<Hash>, DbError> {
        let Some(raw) = self.reindex_root.read(REINDEX_ROOT_KEY)? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
