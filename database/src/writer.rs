//! Batch and direct database write abstractions.

use crate::db::{KeyValueStore, WriteBatch};
use crate::errors::DbError;

/// Synchronous write contract implemented by direct and batched writers.
pub trait DbWriter {
    /// Writes or queues a key/value insertion.
    fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<(), DbError>;

    /// Executes or queues a key deletion.
    fn delete(&mut self, key: Vec<u8>) -> Result<(), DbError>;
}

/// Immediate write-through writer backed by a [`KeyValueStore`].
pub struct DirectDbWriter<'a, S: KeyValueStore> {
    store: &'a S,
}

impl<'a, S: KeyValueStore> DirectDbWriter<'a, S> {
    /// Creates a [`DirectDbWriter`] targeting `store`.
    pub const fn new(store: &'a S) -> Self {
        Self { store }
    }
}

impl<S: KeyValueStore> DbWriter for DirectDbWriter<'_, S> {
    fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<(), DbError> {
        self.store.put(&key, &value)
    }

    fn delete(&mut self, key: Vec<u8>) -> Result<(), DbError> {
        self.store.delete(&key)
    }
}

/// Buffered batch writer applied atomically on `flush`.
#[derive(Debug, Default)]
pub struct MemoryBatchWriter {
    batch: WriteBatch,
}

impl MemoryBatchWriter {
    /// Creates an empty [`MemoryBatchWriter`].
    pub const fn new() -> Self {
        Self {
            batch: WriteBatch::new(),
        }
    }

    /// Applies all queued writes atomically to `store`.
    pub fn flush<S: KeyValueStore>(self, store: &S) -> Result<(), DbError> {
        store.write_batch(self.batch)
    }
}

impl DbWriter for MemoryBatchWriter {
    fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<(), DbError> {
        self.batch.put(key, value);
        Ok(())
    }

    fn delete(&mut self, key: Vec<u8>) -> Result<(), DbError> {
        self.batch.delete(key);
        Ok(())
    }
}
