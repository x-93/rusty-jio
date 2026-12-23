//! Bounded/TTL in-memory cache of DAA/past-median-time block windows.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::Duration;

use jio_hashes::Hash;
use jio_utils::expiring_cache::ExpiringCache;

use crate::processes::ghostdag::ordering::SortableBlock;

/// Min-heap of [`SortableBlock`] ordered by ascending `blue_work`.
pub type BlockWindowHeap = BinaryHeap<Reverse<SortableBlock>>;

#[derive(Debug)]
pub struct BlockWindowCache {
    cache: ExpiringCache<Hash, Vec<Hash>>,
}

impl BlockWindowCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            cache: ExpiringCache::new(ttl),
        }
    }

    pub fn insert(&mut self, block_hash: Hash, window: Vec<Hash>) {
        self.cache.insert(block_hash, window);
    }

    pub fn get(&mut self, block_hash: &Hash) -> Option<&Vec<Hash>> {
        self.cache.get(block_hash)
    }
}
