//! GHOSTDAG cluster metadata store.

use std::io::{Read, Write};
use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
pub use jio_consensus_core::KType;
use jio_consensus_core::blockhash::BlockHashes;
use jio_consensus_core::{BlockHashMap, BlueWorkType, HashMapCustomHasher};
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};
use crate::processes::ghostdag::ordering::SortableBlock;

/// Shared map of block hashes to anticone sizes.
pub type HashKTypeMap = Arc<BlockHashMap<KType>>;

/// GHOSTDAG ordering metadata stored per block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GhostdagData {
    /// Cumulative count of blue blocks in the block's past.
    pub blue_score: u64,
    /// Cumulative proof-of-work of blue blocks in the block's past.
    pub blue_work: BlueWorkType,
    /// Selected highest-blue-work parent block hash.
    pub selected_parent: Hash,
    /// Blue blocks in this block's mergeset (selected parent first).
    pub mergeset_blues: BlockHashes,
    /// Red blocks in this block's mergeset.
    pub mergeset_reds: BlockHashes,
    /// Anticone sizes of mergeset blues within this block's blue set.
    pub blues_anticone_sizes: HashKTypeMap,
}

impl BorshSerialize for GhostdagData {
    fn serialize<W: Write>(&self, writer: &mut W) -> std::io::Result<()> {
        self.blue_score.serialize(writer)?;
        self.blue_work.serialize(writer)?;
        self.selected_parent.serialize(writer)?;
        (*self.mergeset_blues).serialize(writer)?;
        (*self.mergeset_reds).serialize(writer)?;
        let entries: Vec<(Hash, KType)> = self
            .blues_anticone_sizes
            .iter()
            .map(|(k, v)| (*k, *v))
            .collect();
        entries.serialize(writer)
    }
}

impl BorshDeserialize for GhostdagData {
    fn deserialize_reader<R: Read>(reader: &mut R) -> std::io::Result<Self> {
        let blue_score = u64::deserialize_reader(reader)?;
        let blue_work = BlueWorkType::deserialize_reader(reader)?;
        let selected_parent = Hash::deserialize_reader(reader)?;
        let blues = Vec::<Hash>::deserialize_reader(reader)?;
        let reds = Vec::<Hash>::deserialize_reader(reader)?;
        let entries = Vec::<(Hash, KType)>::deserialize_reader(reader)?;
        let mut map = BlockHashMap::with_capacity(entries.len());
        for (k, v) in entries {
            map.insert(k, v);
        }
        Ok(Self {
            blue_score,
            blue_work,
            selected_parent,
            mergeset_blues: Arc::new(blues),
            mergeset_reds: Arc::new(reds),
            blues_anticone_sizes: Arc::new(map),
        })
    }
}

impl GhostdagData {
    /// Constructs a [`GhostdagData`] from its fields.
    pub fn new(
        blue_score: u64,
        blue_work: BlueWorkType,
        selected_parent: Hash,
        mergeset_blues: BlockHashes,
        mergeset_reds: BlockHashes,
        blues_anticone_sizes: HashKTypeMap,
    ) -> Self {
        Self {
            blue_score,
            blue_work,
            selected_parent,
            mergeset_blues,
            mergeset_reds,
            blues_anticone_sizes,
        }
    }

    /// Initializes a [`GhostdagData`] with `selected_parent` as its first blue block.
    pub fn new_with_selected_parent(selected_parent: Hash, k: KType) -> Self {
        let mut blues = Vec::with_capacity(usize::from(k) + 1);
        blues.push(selected_parent);
        let mut anticone_sizes = BlockHashMap::with_capacity(usize::from(k) + 1);
        anticone_sizes.insert(selected_parent, 0);
        Self {
            blue_score: 0,
            blue_work: BlueWorkType::ZERO,
            selected_parent,
            mergeset_blues: Arc::new(blues),
            mergeset_reds: Arc::new(Vec::new()),
            blues_anticone_sizes: Arc::new(anticone_sizes),
        }
    }

    /// Records `block` as blue along with its anticone size and updated peer anticone sizes.
    pub fn add_blue(
        &mut self,
        block: Hash,
        blue_anticone_size: KType,
        blues_anticone_sizes: &BlockHashMap<KType>,
    ) {
        Arc::make_mut(&mut self.mergeset_blues).push(block);
        let map = Arc::make_mut(&mut self.blues_anticone_sizes);
        for (&peer, &size) in blues_anticone_sizes {
            map.insert(peer, size.saturating_add(1));
        }
        map.insert(block, blue_anticone_size);
    }

    /// Records `block` as red.
    pub fn add_red(&mut self, block: Hash) {
        Arc::make_mut(&mut self.mergeset_reds).push(block);
    }

    /// Sets the finalized `blue_score` and `blue_work`.
    pub fn finalize_score_and_work(&mut self, blue_score: u64, blue_work: BlueWorkType) {
        self.blue_score = blue_score;
        self.blue_work = blue_work;
    }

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
    /// Returns the stored `selected_parent` for `hash`.
    fn get_selected_parent(&self, hash: Hash) -> Result<Hash, DbError>;
    /// Returns the stored `blues_anticone_sizes` for `hash`.
    fn get_blues_anticone_sizes(&self, hash: Hash) -> Result<HashKTypeMap, DbError>;
    /// Returns the full stored [`GhostdagData`] for `hash`.
    fn get_data(&self, hash: Hash) -> Result<Arc<GhostdagData>, DbError>;
}

impl<S: KeyValueStore> GhostdagStoreReader for DbGhostdagStore<S> {
    fn get_blue_score(&self, hash: Hash) -> Result<u64, DbError> {
        Ok(self.get(hash)?.map_or(0, |gd| gd.blue_score))
    }

    fn get_blue_work(&self, hash: Hash) -> Result<BlueWorkType, DbError> {
        Ok(self
            .get(hash)?
            .map_or(BlueWorkType::ZERO, |gd| gd.blue_work))
    }

    fn get_selected_parent(&self, hash: Hash) -> Result<Hash, DbError> {
        Ok(self.get(hash)?.ok_or(DbError::KeyNotFound)?.selected_parent)
    }

    fn get_blues_anticone_sizes(&self, hash: Hash) -> Result<HashKTypeMap, DbError> {
        Ok(self
            .get(hash)?
            .ok_or(DbError::KeyNotFound)?
            .blues_anticone_sizes)
    }

    fn get_data(&self, hash: Hash) -> Result<Arc<GhostdagData>, DbError> {
        Ok(Arc::new(self.get(hash)?.ok_or(DbError::KeyNotFound)?))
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
