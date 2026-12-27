//! GHOSTDAG cluster metadata store.

use std::io::{Read, Write};
use std::sync::{Arc, RwLock};

use borsh::{BorshDeserialize, BorshSerialize};
pub use jio_consensus_core::KType;
use jio_consensus_core::blockhash::BlockHashes;
use jio_consensus_core::{BlockHashMap, BlueWorkType, HashMapCustomHasher};
use jio_database::access::DbAccess;
use jio_database::cache::{CachePolicy, DbCache};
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
        Ok(self.get_arc(hash)?.map_or(0, |gd| gd.blue_score))
    }

    fn get_blue_work(&self, hash: Hash) -> Result<BlueWorkType, DbError> {
        Ok(self
            .get_arc(hash)?
            .map_or(BlueWorkType::ZERO, |gd| gd.blue_work))
    }

    fn get_selected_parent(&self, hash: Hash) -> Result<Hash, DbError> {
        Ok(self
            .get_arc(hash)?
            .ok_or(DbError::KeyNotFound)?
            .selected_parent)
    }

    fn get_blues_anticone_sizes(&self, hash: Hash) -> Result<HashKTypeMap, DbError> {
        Ok(Arc::clone(
            &self
                .get_arc(hash)?
                .ok_or(DbError::KeyNotFound)?
                .blues_anticone_sizes,
        ))
    }

    fn get_data(&self, hash: Hash) -> Result<Arc<GhostdagData>, DbError> {
        self.get_arc(hash)?.ok_or(DbError::KeyNotFound)
    }
}

/// Persistent + typed-`Arc` cached store mapping block [`Hash`] -> [`GhostdagData`].
///
/// Lock ordering is strictly `cache` → `access` (`store`).
#[derive(Debug)]
pub struct DbGhostdagStore<S: KeyValueStore> {
    access: DbAccess<S>,
    cache: RwLock<DbCache<Hash, Arc<GhostdagData>>>,
}

impl<S: KeyValueStore> DbGhostdagStore<S> {
    /// Creates a new [`DbGhostdagStore`] over `store` with a bounded typed cache governed by `policy`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::Ghostdag.into()),
            cache: RwLock::new(DbCache::new(policy)),
        }
    }

    /// Inserts `data` for block `hash`, keeping the typed cache coherent with storage.
    pub fn insert(&self, hash: Hash, data: &GhostdagData) -> Result<(), DbError> {
        let encoded = encode_borsh(data)?;
        let cached = Arc::new(data.clone());
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.write(hash.as_ref(), &encoded)?;
        guard.insert(hash, cached);
        Ok(())
    }

    /// Removes GHOSTDAG data for `hash` from storage and invalidates the cache entry.
    pub fn delete(&self, hash: Hash) -> Result<(), DbError> {
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        self.access.delete(hash.as_ref())?;
        guard.remove(&hash);
        Ok(())
    }

    fn get_arc(&self, hash: Hash) -> Result<Option<Arc<GhostdagData>>, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if let Some(hit) = guard.get(&hash) {
                return Ok(Some(hit));
            }
        }
        let mut guard = self.cache.write().map_err(|_| DbError::LockPoisoned)?;
        if let Some(hit) = guard.get(&hash) {
            return Ok(Some(hit));
        }
        let Some(raw) = self.access.read(hash.as_ref())? else {
            return Ok(None);
        };
        let decoded = Arc::new(decode_borsh(&raw)?);
        guard.insert(hash, Arc::clone(&decoded));
        Ok(Some(decoded))
    }

    /// Reads [`GhostdagData`] for `hash`.
    pub fn get(&self, hash: Hash) -> Result<Option<GhostdagData>, DbError> {
        Ok(self.get_arc(hash)?.map(|gd| (*gd).clone()))
    }

    /// Returns `true` if `hash` has GHOSTDAG data stored.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        {
            let guard = self.cache.read().map_err(|_| DbError::LockPoisoned)?;
            if guard.contains_key(&hash) {
                return Ok(true);
            }
        }
        self.access.has(hash.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_database::db::{DbEntries, MemoryStore, WriteBatch};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingStore {
        inner: MemoryStore,
        get_calls: AtomicUsize,
    }

    impl CountingStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                get_calls: AtomicUsize::new(0),
            }
        }

        fn gets(&self) -> usize {
            self.get_calls.load(Ordering::Relaxed)
        }
    }

    impl KeyValueStore for CountingStore {
        fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
            self.get_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.get(key)
        }

        fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
            self.inner.put(key, value)
        }

        fn delete(&self, key: &[u8]) -> Result<(), DbError> {
            self.inner.delete(key)
        }

        fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
            self.inner.contains(key)
        }

        fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
            self.inner.write_batch(batch)
        }

        fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
            self.inner.prefix_scan(prefix)
        }
    }

    #[test]
    fn typed_cache_skips_decode_and_stays_coherent_on_update_and_delete() {
        let backing = Arc::new(CountingStore::new());
        let store = DbGhostdagStore::new(Arc::clone(&backing), CachePolicy { max_items: 4 });
        let h1 = Hash::from_u64_word(1);
        let p1 = Hash::from_u64_word(10);
        let p2 = Hash::from_u64_word(20);

        let mut gd1 = GhostdagData::new_with_selected_parent(p1, 18);
        gd1.finalize_score_and_work(5, BlueWorkType::from(100u64));
        store.insert(h1, &gd1).unwrap();

        // All typed reader calls hit cache with zero backing store reads and share the same Arc.
        let a = store.get_data(h1).unwrap();
        let b = store.get_data(h1).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(store.get_blue_score(h1).unwrap(), 5);
        assert_eq!(store.get_blue_work(h1).unwrap(), BlueWorkType::from(100u64));
        assert_eq!(store.get_selected_parent(h1).unwrap(), p1);
        assert_eq!(
            store.get_blues_anticone_sizes(h1).unwrap().get(&p1),
            Some(&0)
        );
        assert_eq!(backing.gets(), 0);

        // Overwrite updates both storage and typed cache.
        let mut gd2 = GhostdagData::new_with_selected_parent(p2, 18);
        gd2.finalize_score_and_work(9, BlueWorkType::from(250u64));
        store.insert(h1, &gd2).unwrap();
        assert_eq!(store.get_blue_score(h1).unwrap(), 9);
        assert_eq!(store.get_blue_work(h1).unwrap(), BlueWorkType::from(250u64));
        assert_eq!(store.get_selected_parent(h1).unwrap(), p2);
        assert_eq!(backing.gets(), 0);

        // Delete removes from storage and invalidates cache.
        store.delete(h1).unwrap();
        assert!(!store.has(h1).unwrap());
        assert_eq!(store.get(h1).unwrap(), None);
        assert_eq!(backing.gets(), 1);
    }
}
