//! Virtual UTXO set store implementing [`UtxoView`].

use std::sync::Arc;

use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_consensus_core::utxo::utxo_view::UtxoView;
use jio_database::access::DbAccess;
use jio_database::db::{KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Persistent virtual UTXO set store keyed by [`TransactionOutpoint`].
#[derive(Debug)]
pub struct DbUtxoSetStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbUtxoSetStore<S> {
    /// Creates a new [`DbUtxoSetStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::VirtualUtxoset.into()),
        }
    }

    /// Inserts or overwrites `entry` at `outpoint`.
    pub fn put(&self, outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Result<(), DbError> {
        self.access
            .write(&encode_borsh(outpoint)?, &encode_borsh(entry)?)
    }

    /// Removes `outpoint` from the virtual UTXO set.
    pub fn delete(&self, outpoint: &TransactionOutpoint) -> Result<(), DbError> {
        self.access.delete(&encode_borsh(outpoint)?)
    }

    /// Stages all removals and insertions from `diff` into `batch` without committing.
    ///
    /// Removals are queued before insertions so overlapping entries resolve identically
    /// to sequential delete-then-put application.
    pub fn stage_diff(&self, batch: &mut WriteBatch, diff: &UtxoDiff) -> Result<(), DbError> {
        for outpoint in diff.remove.keys() {
            batch.delete(self.access.prefixed_key(&encode_borsh(outpoint)?));
        }
        for (outpoint, entry) in &diff.add {
            batch.put(
                self.access.prefixed_key(&encode_borsh(outpoint)?),
                encode_borsh(entry)?,
            );
        }
        Ok(())
    }

    /// Applies `diff` to the persisted virtual UTXO set atomically in a single [`WriteBatch`].
    pub fn apply_diff(&self, diff: &UtxoDiff) -> Result<(), DbError> {
        if diff.remove.is_empty() && diff.add.is_empty() {
            return Ok(());
        }
        let mut batch = WriteBatch::with_capacity(diff.remove.len() + diff.add.len());
        self.stage_diff(&mut batch, diff)?;
        self.access.write_batch(batch)
    }

    /// Scans all persisted `(TransactionOutpoint, UtxoEntry)` pairs from the virtual UTXO set.
    pub fn entries(&self) -> Result<Vec<(TransactionOutpoint, UtxoEntry)>, DbError> {
        let rows = self.access.scan()?;
        let mut out = Vec::with_capacity(rows.len());
        for (k, v) in rows {
            out.push((decode_borsh(&k)?, decode_borsh(&v)?));
        }
        Ok(out)
    }
}

impl<S: KeyValueStore> UtxoView for DbUtxoSetStore<S> {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        let key = encode_borsh(outpoint).ok()?;
        let raw = self.access.read(&key).ok()??;
        decode_borsh(&raw).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_consensus_core::tx::ScriptPublicKey;
    use jio_database::db::{DbEntries, MemoryStore};
    use jio_hashes::Hash;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingStore {
        inner: MemoryStore,
        put_calls: AtomicUsize,
        delete_calls: AtomicUsize,
        batch_calls: AtomicUsize,
    }

    impl CountingStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                put_calls: AtomicUsize::new(0),
                delete_calls: AtomicUsize::new(0),
                batch_calls: AtomicUsize::new(0),
            }
        }
    }

    impl KeyValueStore for CountingStore {
        fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
            self.inner.get(key)
        }

        fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
            self.put_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.put(key, value)
        }

        fn delete(&self, key: &[u8]) -> Result<(), DbError> {
            self.delete_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.delete(key)
        }

        fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
            self.inner.contains(key)
        }

        fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
            self.batch_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.write_batch(batch)
        }

        fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
            self.inner.prefix_scan(prefix)
        }
    }

    #[test]
    fn apply_diff_commits_atomically_in_single_batch() {
        let backing = Arc::new(CountingStore::new());
        let utxos = DbUtxoSetStore::new(Arc::clone(&backing));

        let op1 = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let op2 = TransactionOutpoint::new(Hash::from_u64_word(2), 0);
        let op3 = TransactionOutpoint::new(Hash::from_u64_word(3), 1);
        let entry =
            |amount| UtxoEntry::new(amount, ScriptPublicKey::new(0, vec![1, 2, 3]), 10, false);

        utxos.put(&op1, &entry(100)).unwrap();
        assert_eq!(backing.put_calls.load(Ordering::Relaxed), 1);

        // Empty diff performs no batch write.
        utxos.apply_diff(&UtxoDiff::default()).unwrap();
        assert_eq!(backing.batch_calls.load(Ordering::Relaxed), 0);

        let mut diff = UtxoDiff::default();
        diff.remove.insert(op1, entry(100));
        diff.add.insert(op2, entry(200));
        diff.add.insert(op3, entry(300));
        utxos.apply_diff(&diff).unwrap();

        // Exactly one atomic batch write and zero per-entry put/delete calls from apply_diff.
        assert_eq!(backing.batch_calls.load(Ordering::Relaxed), 1);
        assert_eq!(backing.put_calls.load(Ordering::Relaxed), 1);
        assert_eq!(backing.delete_calls.load(Ordering::Relaxed), 0);
        assert_eq!(utxos.get(&op1), None);
        assert_eq!(utxos.get(&op2), Some(entry(200)));
        assert_eq!(utxos.get(&op3), Some(entry(300)));
    }
}
