//! GHOSTDAG cluster metadata store.

use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::{BlueWorkType, KType};
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};
use crate::processes::ghostdag::ordering::SortableBlock;

/// GHOSTDAG ordering metadata stored per block.
#[derive(Debug, Clone, PartialEq, Eq, Default, BorshSerialize, BorshDeserialize)]
pub struct GhostdagData {
    /// Cumulative count of blue blocks in the block's past.
    pub blue_score: u64,
    /// Cumulative proof-of-work of blue blocks in the block's past.
    pub blue_work: BlueWorkType,
    /// Selected highest-blue-work parent block hash.
    pub selected_parent: Hash,
    /// Blue blocks in this block's mergeset (selected parent first).
    pub mergeset_blues: Vec<Hash>,
    /// Red blocks in this block's mergeset.
    pub mergeset_reds: Vec<Hash>,
    /// Anticone sizes of mergeset blues within this block's blue set.
    pub blues_anticone_sizes: Vec<(Hash, KType)>,
}

impl GhostdagData {
    /// Total number of blocks in this block's mergeset (`blues + reds`).
    pub fn mergeset_size(&self) -> usize {
        self.mergeset_blues.len() + self.mergeset_reds.len()
    }

    /// Iterates over all block hashes in this block's mergeset (`blues` then `reds`).
    pub fn unordered_mergeset(&self) -> impl Iterator<Item = Hash> + '_ {
        self.mergeset_blues
            .iter()
            .copied()
            .chain(self.mergeset_reds.iter().copied())
    }

    /// Iterates over mergeset blocks excluding `selected_parent` in ascending `SortableBlock` order.
    pub fn ascending_mergeset_without_selected_parent<'a>(
        &'a self,
        store: &'a (impl GhostdagStoreReader + ?Sized),
    ) -> impl Iterator<Item = SortableBlock> + 'a {
        let mut blocks: Vec<SortableBlock> = self
            .unordered_mergeset()
            .filter(|&h| h != self.selected_parent)
            .map(|h| SortableBlock::new(h, store.get_blue_work(h).unwrap_or_default()))
            .collect();
        blocks.sort_unstable();
        blocks.into_iter()
    }
}

/// Read-only GHOSTDAG metadata accessor trait.
pub trait GhostdagStoreReader {
    /// Returns the stored `blue_score` for `hash`.
    fn get_blue_score(&self, hash: Hash) -> Result<u64, DbError>;
    /// Returns the stored `blue_work` for `hash`.
    fn get_blue_work(&self, hash: Hash) -> Result<BlueWorkType, DbError>;
}

impl<S: KeyValueStore> GhostdagStoreReader for DbGhostdagStore<S> {
    fn get_blue_score(&self, hash: Hash) -> Result<u64, DbError> {
        Ok(self.get(hash)?.map_or(0, |gd| gd.blue_score))
    }

    fn get_blue_work(&self, hash: Hash) -> Result<BlueWorkType, DbError> {
        Ok(self.get(hash)?.map_or(BlueWorkType::ZERO, |gd| gd.blue_work))
    }
}

/// Persistent + cached store mapping block [`Hash`] -> [`GhostdagData`].
#[derive(Debug)]
pub struct DbGhostdagStore<S: KeyValueStore> {
    access: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbGhostdagStore<S> {
    /// Creates a new [`DbGhostdagStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: CachedDbAccess::new(store, DatabaseStorePrefixes::Ghostdag.into(), policy),
        }
    }

    /// Inserts `data` for block `hash`.
    pub fn insert(&self, hash: Hash, data: &GhostdagData) -> Result<(), DbError> {
        self.access.write(hash.as_ref(), &encode_borsh(data)?)
    }

    /// Reads [`GhostdagData`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<GhostdagData>, DbError> {
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Returns `true` if `hash` has GHOSTDAG data stored.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.access.has(hash.as_ref())
    }
}
