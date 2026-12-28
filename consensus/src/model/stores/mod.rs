//! Consensus database store modules and Borsh codec helpers.

pub mod acceptance_data;
pub mod block_transactions;
pub mod block_window_cache;
pub mod children;
pub mod daa;
pub mod depth;
pub mod ghostdag;
pub mod headers;
pub mod headers_selected_tip;
pub mod past_pruning_points;
pub mod pruning;
pub mod pruning_utxoset;
pub mod reachability;
pub mod relations;
pub mod selected_chain;
pub mod statuses;
pub mod tips;
pub mod utxo_diffs;
pub mod utxo_multisets;
pub mod utxo_set;
pub mod virtual_state;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::db::{KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;
use jio_quhash::{Digest384, QuHash384Opening};

use crate::model::stores::utxo_diffs::DbUtxoDiffsStore;
use crate::model::stores::utxo_multisets::DbUtxoMultisetsStore;
use crate::model::stores::utxo_set::DbUtxoSetStore;
use crate::model::stores::virtual_state::{DbVirtualStateStore, VirtualState};

/// Serializes `value` with Borsh, mapping encoding errors into [`DbError::Backend`].
pub(crate) fn encode_borsh<T: BorshSerialize>(value: &T) -> Result<Vec<u8>, DbError> {
    borsh::to_vec(value).map_err(|err| DbError::Backend(err.to_string()))
}

/// Deserializes `bytes` with Borsh, mapping decoding errors into [`DbError::Backend`].
pub(crate) fn decode_borsh<T: BorshDeserialize>(bytes: &[u8]) -> Result<T, DbError> {
    T::try_from_slice(bytes).map_err(|err| DbError::Backend(err.to_string()))
}

/// Key under [`DatabaseStorePrefixes::VirtualState`] storing the persisted `QuHash384` opening.
/// Disjoint from `DbVirtualStateStore`'s `b"virtual-state"` key (zero prefix collision).
const QUHASH384_OPENING_KEY: &[u8] = b"quhash384-opening";

/// Crash-consistent persisted `QuHash384` opening written atomically with [`VirtualState`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PersistedQuHash384Opening {
    /// 48-byte `QuHash384` commitment root of the active virtual state.
    pub digest: Digest384,
    /// Opening witnessing the active virtual state's queue.
    pub opening: QuHash384Opening,
    /// Optional checkpoint opening for `virtual_selected_parent` when `tail_diff` is non-empty.
    /// When `None`, `virtual_selected_parent` equals the active virtual state directly.
    pub vsp_checkpoint: Option<(Digest384, QuHash384Opening)>,
}

fn quhash384_opening_db_key() -> Vec<u8> {
    let mut key = Vec::with_capacity(1 + QUHASH384_OPENING_KEY.len());
    key.push(u8::from(DatabaseStorePrefixes::VirtualState));
    key.extend_from_slice(QUHASH384_OPENING_KEY);
    key
}

/// Loads the persisted [`PersistedQuHash384Opening`] written atomically with [`VirtualState`].
pub fn load_persisted_quhash384_opening<S: KeyValueStore>(
    store: &S,
) -> Result<Option<PersistedQuHash384Opening>, DbError> {
    let Some(raw) = store.get(&quhash384_opening_db_key())? else {
        return Ok(None);
    };
    Ok(Some(decode_borsh(&raw)?))
}

/// Persists `state` directly (used once when initializing a fresh genesis database).
pub fn save_persisted_quhash384_opening<S: KeyValueStore>(
    store: &S,
    state: &PersistedQuHash384Opening,
) -> Result<(), DbError> {
    store.put(&quhash384_opening_db_key(), &encode_borsh(state)?)
}

/// Arguments for atomically committing a virtual BlockDAG transition across all virtual stores.
#[derive(Debug)]
pub struct VirtualTransition<'a> {
    /// Net UTXO diff applied to `utxo_set`.
    pub net_virtual_diff: &'a UtxoDiff,
    /// Key in `utxo_diffs` storing the virtual mergeset tail diff (e.g. `Hash::ZERO`).
    pub tail_diff_key: Hash,
    /// Updated tail diff to persist at `tail_diff_key`, or `None` to delete it.
    pub tail_diff: Option<&'a UtxoDiff>,
    /// Block hash receiving `utxo_commitment` in `utxo_commitments` (new virtual selected parent).
    pub commitment_block: Hash,
    /// Updated UTXO set commitment digest stored at `commitment_block`.
    pub utxo_commitment: Hash,
    /// Final persisted [`VirtualState`].
    pub next_virtual_state: &'a VirtualState,
    /// Exact [`PersistedQuHash384Opening`] staged into the **same** single [`WriteBatch`].
    pub quhash384_opening: Option<&'a PersistedQuHash384Opening>,
}

/// Atomically commits a virtual transition across `utxo_set`, `utxo_diffs`,
/// `utxo_commitments`, and `virtual_state` in a **single** [`WriteBatch`].
///
/// Global lock ordering is strictly:
/// `utxo_diffs.cache` → `utxo_commitments.cache` → `virtual_state.cache` → `store` (`wal` → `entries`).
///
/// All serialization completes **before** acquiring any cache lock. All three cache write locks
/// remain held across `store.write_batch(batch)` and the subsequent in-memory updates so
/// concurrent readers never observe torn state, and caches are updated **only after**
/// `write_batch` returns `Ok(())`.
pub fn commit_virtual_transition<S: KeyValueStore>(
    store: &S,
    utxo_set: &DbUtxoSetStore<S>,
    utxo_diffs: &DbUtxoDiffsStore<S>,
    utxo_commitments: &DbUtxoMultisetsStore<S>,
    virtual_state: &DbVirtualStateStore<S>,
    transition: &VirtualTransition<'_>,
) -> Result<(), DbError> {
    let est_ops = transition
        .net_virtual_diff
        .remove
        .len()
        .saturating_add(transition.net_virtual_diff.add.len())
        .saturating_add(3)
        .saturating_add(usize::from(transition.quhash384_opening.is_some()));
    let mut batch = WriteBatch::with_capacity(est_ops);
    utxo_set.stage_diff(&mut batch, transition.net_virtual_diff)?;
    let staged_tail_diff = match transition.tail_diff {
        Some(diff) => Some(utxo_diffs.stage_insert(&mut batch, transition.tail_diff_key, diff)?),
        None => {
            utxo_diffs.stage_delete(&mut batch, transition.tail_diff_key);
            None
        }
    };
    utxo_commitments.stage_insert(
        &mut batch,
        transition.commitment_block,
        transition.utxo_commitment,
    )?;
    virtual_state.stage_set(&mut batch, transition.next_virtual_state)?;
    if let Some(opening) = transition.quhash384_opening {
        batch.put(quhash384_opening_db_key(), encode_borsh(opening)?);
    }

    let mut diffs_guard = utxo_diffs.cache_write_lock()?;
    let mut commitments_guard = utxo_commitments.cache_write_lock()?;
    let mut vs_guard = virtual_state.cache_write_lock()?;

    store.write_batch(batch)?;

    match staged_tail_diff {
        Some(arc_diff) => diffs_guard.insert(transition.tail_diff_key, arc_diff),
        None => diffs_guard.remove(&transition.tail_diff_key),
    }
    commitments_guard.insert(transition.commitment_block, transition.utxo_commitment);
    *vs_guard = Some(transition.next_virtual_state.clone());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use jio_consensus_core::tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry};
    use jio_consensus_core::utxo::utxo_view::UtxoView;
    use jio_database::cache::CachePolicy;
    use jio_database::db::{DbEntries, MemoryStore};

    struct FaultableCountingStore {
        inner: MemoryStore,
        fail_batches: AtomicBool,
        put_calls: AtomicUsize,
        delete_calls: AtomicUsize,
        batch_calls: AtomicUsize,
    }

    impl FaultableCountingStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                fail_batches: AtomicBool::new(false),
                put_calls: AtomicUsize::new(0),
                delete_calls: AtomicUsize::new(0),
                batch_calls: AtomicUsize::new(0),
            }
        }
    }

    impl KeyValueStore for FaultableCountingStore {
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
            if self.fail_batches.load(Ordering::Relaxed) {
                return Err(DbError::Backend("injected batch failure".to_string()));
            }
            self.inner.write_batch(batch)
        }

        fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
            self.inner.prefix_scan(prefix)
        }
    }

    #[test]
    fn commit_virtual_transition_single_batch_and_rollback_safe_caches() {
        let backing = Arc::new(FaultableCountingStore::new());
        let utxo_set = DbUtxoSetStore::new(Arc::clone(&backing));
        let utxo_diffs = DbUtxoDiffsStore::new(Arc::clone(&backing), CachePolicy { max_items: 8 });
        let utxo_commitments =
            DbUtxoMultisetsStore::new(Arc::clone(&backing), CachePolicy { max_items: 8 });
        let virtual_state = DbVirtualStateStore::new(Arc::clone(&backing));

        let op1 = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let op2 = TransactionOutpoint::new(Hash::from_u64_word(2), 0);
        let entry = |amt| UtxoEntry::new(amt, ScriptPublicKey::new(0, vec![1, 2]), 10, false);

        let vsp1 = Hash::from_u64_word(10);
        let c1 = Hash::from_u64_word(100);
        let mut net1 = UtxoDiff::default();
        net1.add.insert(op1, entry(50));
        let mut tail1 = UtxoDiff::default();
        tail1.add.insert(op1, entry(50));
        let vs1 = VirtualState {
            parents: vec![vsp1],
            daa_score: 1,
            bits: 0x1d00_ffff,
            past_median_time: 1000,
            utxo_commitment: c1,
            ..VirtualState::default()
        };

        // 1. All 4 stores commit in exactly 1 write_batch call and 0 put/delete calls.
        commit_virtual_transition(
            backing.as_ref(),
            &utxo_set,
            &utxo_diffs,
            &utxo_commitments,
            &virtual_state,
            &VirtualTransition {
                net_virtual_diff: &net1,
                tail_diff_key: Hash::ZERO,
                tail_diff: Some(&tail1),
                commitment_block: vsp1,
                utxo_commitment: c1,
                next_virtual_state: &vs1,
                quhash384_opening: None,
            },
        )
        .unwrap();
        assert_eq!(backing.batch_calls.load(Ordering::Relaxed), 1);
        assert_eq!(backing.put_calls.load(Ordering::Relaxed), 0);
        assert_eq!(backing.delete_calls.load(Ordering::Relaxed), 0);
        assert_eq!(utxo_set.get(&op1), Some(entry(50)));
        assert_eq!(utxo_diffs.get(Hash::ZERO).unwrap(), Some(tail1.clone()));
        assert_eq!(utxo_commitments.get(vsp1).unwrap(), Some(c1));
        assert_eq!(virtual_state.get().unwrap(), Some(vs1.clone()));

        // 2. Failing write_batch must leave ALL in-memory caches and disk state untouched.
        backing.fail_batches.store(true, Ordering::Relaxed);
        let vsp2 = Hash::from_u64_word(20);
        let c2 = Hash::from_u64_word(200);
        let mut net2 = UtxoDiff::default();
        net2.remove.insert(op1, entry(50));
        net2.add.insert(op2, entry(75));
        let vs2 = VirtualState {
            parents: vec![vsp2],
            daa_score: 2,
            utxo_commitment: c2,
            ..vs1.clone()
        };

        assert!(
            commit_virtual_transition(
                backing.as_ref(),
                &utxo_set,
                &utxo_diffs,
                &utxo_commitments,
                &virtual_state,
                &VirtualTransition {
                    net_virtual_diff: &net2,
                    tail_diff_key: Hash::ZERO,
                    tail_diff: None,
                    commitment_block: vsp2,
                    utxo_commitment: c2,
                    next_virtual_state: &vs2,
                    quhash384_opening: None,
                },
            )
            .is_err()
        );
        assert_eq!(utxo_set.get(&op1), Some(entry(50)));
        assert_eq!(utxo_set.get(&op2), None);
        assert_eq!(utxo_diffs.get(Hash::ZERO).unwrap(), Some(tail1));
        assert_eq!(utxo_commitments.get(vsp1).unwrap(), Some(c1));
        assert_eq!(utxo_commitments.get(vsp2).unwrap(), None);
        assert_eq!(virtual_state.get().unwrap(), Some(vs1));

        // 3. Re-enabling writes commits tail_diff deletion + new state atomically in 1 batch.
        backing.fail_batches.store(false, Ordering::Relaxed);
        commit_virtual_transition(
            backing.as_ref(),
            &utxo_set,
            &utxo_diffs,
            &utxo_commitments,
            &virtual_state,
            &VirtualTransition {
                net_virtual_diff: &net2,
                tail_diff_key: Hash::ZERO,
                tail_diff: None,
                commitment_block: vsp2,
                utxo_commitment: c2,
                next_virtual_state: &vs2,
                quhash384_opening: None,
            },
        )
        .unwrap();
        assert_eq!(backing.batch_calls.load(Ordering::Relaxed), 3);
        assert_eq!(utxo_set.get(&op1), None);
        assert_eq!(utxo_set.get(&op2), Some(entry(75)));
        assert_eq!(utxo_diffs.get(Hash::ZERO).unwrap(), None);
        assert_eq!(utxo_commitments.get(vsp2).unwrap(), Some(c2));
        assert_eq!(virtual_state.get().unwrap(), Some(vs2));
    }
}
