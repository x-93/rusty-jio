//! Key-value storage traits, atomic write batches, and in-memory backend.

pub mod conn_builder;

use std::collections::BTreeMap;
use std::sync::RwLock;

use crate::errors::DbError;

/// A single atomic mutation in a [`WriteBatch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchOp {
    /// Insert or overwrite `key` with `value`.
    Put(Vec<u8>, Vec<u8>),
    /// Delete `key`.
    Delete(Vec<u8>),
}

/// Ordered collection of mutations committed atomically via [`KeyValueStore::write_batch`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WriteBatch {
    ops: Vec<BatchOp>,
}

impl WriteBatch {
    /// Creates an empty [`WriteBatch`].
    pub const fn new() -> Self {
        Self { ops: Vec::new() }
    }

    /// Creates an empty [`WriteBatch`] with pre-allocated capacity for `capacity` operations.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            ops: Vec::with_capacity(capacity),
        }
    }

    /// Queues a key/value insertion.
    pub fn put(&mut self, key: Vec<u8>, value: Vec<u8>) {
        self.ops.push(BatchOp::Put(key, value));
    }

    /// Queues a key deletion.
    pub fn delete(&mut self, key: Vec<u8>) {
        self.ops.push(BatchOp::Delete(key));
    }

    /// Returns `true` if no operations are queued.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Returns the number of queued operations.
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    /// Consumes the batch into its ordered operations.
    pub fn into_ops(self) -> Vec<BatchOp> {
        self.ops
    }
}

/// Key-value byte entry list returned by prefix scans.
pub type DbEntries = Vec<(Vec<u8>, Vec<u8>)>;

/// Synchronous key-value storage trait with atomic batch writes and prefix scans.
pub trait KeyValueStore: Send + Sync {
    /// Fetches the value associated with `key`, if present.
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError>;

    /// Inserts or overwrites `key` with `value`.
    fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError>;

    /// Removes `key` from the store.
    fn delete(&self, key: &[u8]) -> Result<(), DbError>;

    /// Returns `true` if `key` exists in the store.
    fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
        Ok(self.get(key)?.is_some())
    }

    /// Applies all operations in `batch` atomically.
    fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        for op in batch.into_ops() {
            match op {
                BatchOp::Put(k, v) => self.put(&k, &v)?,
                BatchOp::Delete(k) => self.delete(&k)?,
            }
        }
        Ok(())
    }

    /// Returns all `(key, value)` pairs whose key begins with `prefix`, ordered lexicographically.
    fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError>;
}

/// Thread-safe in-memory [`KeyValueStore`] backed by a `BTreeMap`.
#[derive(Debug, Default)]
pub struct MemoryStore {
    entries: RwLock<BTreeMap<Vec<u8>, Vec<u8>>>,
}

impl MemoryStore {
    /// Creates an empty [`MemoryStore`].
    pub const fn new() -> Self {
        Self {
            entries: RwLock::new(BTreeMap::new()),
        }
    }
}

impl KeyValueStore for MemoryStore {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        Ok(guard.get(key).cloned())
    }

    fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.remove(key);
        Ok(())
    }

    fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        Ok(guard.contains_key(key))
    }

    fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        let ops = batch.into_ops();
        if ops.is_empty() {
            return Ok(());
        }
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        for op in ops {
            match op {
                BatchOp::Put(k, v) => {
                    guard.insert(k, v);
                }
                BatchOp::Delete(k) => {
                    guard.remove(&k);
                }
            }
        }
        Ok(())
    }

    fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        let out = guard
            .range::<[u8], _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_crud_batch_and_prefix_scan() {
        let store = MemoryStore::new();
        assert_eq!(store.contains(b"k1"), Ok(false));

        let mut batch = WriteBatch::new();
        batch.put(b"a:1".to_vec(), b"v1".to_vec());
        batch.put(b"a:2".to_vec(), b"v2".to_vec());
        batch.put(b"b:1".to_vec(), b"v3".to_vec());
        batch.delete(b"a:1".to_vec());
        store.write_batch(batch).expect("atomic batch succeeds");

        assert_eq!(store.contains(b"a:1"), Ok(false));
        assert_eq!(store.get(b"a:2"), Ok(Some(b"v2".to_vec())));

        let a_rows = store.prefix_scan(b"a:").expect("prefix scan");
        assert_eq!(a_rows, vec![(b"a:2".to_vec(), b"v2".to_vec())]);
    }
}
