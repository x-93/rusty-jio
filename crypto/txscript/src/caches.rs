use indexmap::IndexMap;
use parking_lot::RwLock;
use std::hash::Hash;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct SigCacheKey {
    pub hash: [u8; 32],
}

impl SigCacheKey {
    pub fn new(hash: [u8; 32]) -> Self {
        Self { hash }
    }
}

#[derive(Clone)]
pub struct Cache<K, V> {
    inner: Arc<RwLock<IndexMap<K, V>>>,
    max_size: usize,
}

impl<K: Hash + Eq + Clone, V: Clone> Cache<K, V> {
    pub fn new(max_size: usize) -> Self {
        Self {
            inner: Arc::new(RwLock::new(IndexMap::with_capacity(max_size))),
            max_size,
        }
    }

    pub fn get(&self, key: &K) -> Option<V> {
        self.inner.read().get(key).cloned()
    }

    pub fn insert(&self, key: K, value: V) {
        let mut guard = self.inner.write();
        if guard.len() >= self.max_size {
            guard.shift_remove_index(0);
        }
        guard.insert(key, value);
    }
}
