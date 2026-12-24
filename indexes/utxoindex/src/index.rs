use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_index_core::{IndexedTxHistoryEntry, IndexedUtxoEntry, UtxoIndexApi};

use crate::stores::indexed_utxos::ScriptUtxoMap;
use crate::stores::store_manager::UtxoIndexStoreManager;
use crate::update_container::UtxoIndexUpdateContainer;

/// Persistent + in-memory UTXO index keyed by [`ScriptPublicKey`].
#[derive(Debug)]
pub struct UtxoIndex<S: KeyValueStore> {
    stores: UtxoIndexStoreManager<S>,
    by_script: RwLock<ScriptUtxoMap>,
    tx_history: RwLock<BTreeMap<ScriptPublicKey, Vec<IndexedTxHistoryEntry>>>,
    circulating_supply: RwLock<u64>,
}

impl<S: KeyValueStore> UtxoIndex<S> {
    /// Creates a new [`UtxoIndex`] backed by `store`.
    pub fn new(store: Arc<S>) -> Result<Self, DbError> {
        let stores = UtxoIndexStoreManager::new(store);
        let supply = stores.supply.load()?;
        let by_script = stores.utxos.load_all()?;

        let mut tx_history: BTreeMap<ScriptPublicKey, Vec<IndexedTxHistoryEntry>> = BTreeMap::new();
        for (spk, bucket) in &by_script {
            let list = tx_history.entry(spk.clone()).or_default();
            for (op, entry) in bucket {
                if !list.iter().any(|e| e.transaction_id == op.transaction_id) {
                    list.push(IndexedTxHistoryEntry {
                        transaction_id: op.transaction_id,
                        block_daa_score: entry.block_daa_score,
                    });
                }
            }
        }

        Ok(Self {
            stores,
            by_script: RwLock::new(by_script),
            tx_history: RwLock::new(tx_history),
            circulating_supply: RwLock::new(supply),
        })
    }

    /// Applies an incremental virtual-chain [`UtxoDiff`] to the index and circulating supply.
    pub fn apply_utxo_diff(&self, diff: &UtxoDiff) -> Result<(), DbError> {
        let mut map = self.by_script.write().map_err(|_| DbError::LockPoisoned)?;
        let mut history = self.tx_history.write().map_err(|_| DbError::LockPoisoned)?;
        let mut supply = self
            .circulating_supply
            .write()
            .map_err(|_| DbError::LockPoisoned)?;
        let mut delta = UtxoIndexUpdateContainer::default();

        let mut new_supply = *supply;
        for entry in diff.remove.values() {
            new_supply = new_supply.saturating_sub(entry.amount);
        }
        for entry in diff.add.values() {
            new_supply = new_supply.saturating_add(entry.amount);
        }

        // Persist atomically before mutating in-memory state.
        self.stores.apply_batch(diff, new_supply)?;

        for (outpoint, entry) in &diff.remove {
            if let Some(bucket) = map.get_mut(&entry.script_public_key) {
                bucket.remove(outpoint);
                if bucket.is_empty() {
                    map.remove(&entry.script_public_key);
                }
            }
            delta.record_tx(
                entry.script_public_key.clone(),
                IndexedTxHistoryEntry {
                    transaction_id: outpoint.transaction_id,
                    block_daa_score: entry.block_daa_score,
                },
            );
        }

        for (outpoint, entry) in &diff.add {
            map.entry(entry.script_public_key.clone())
                .or_default()
                .insert(*outpoint, entry.clone());
            delta.record_tx(
                entry.script_public_key.clone(),
                IndexedTxHistoryEntry {
                    transaction_id: outpoint.transaction_id,
                    block_daa_score: entry.block_daa_score,
                },
            );
        }

        for (spk, entries) in delta.tx_history {
            let list = history.entry(spk).or_default();
            for item in entries {
                if !list.iter().any(|e| e.transaction_id == item.transaction_id) {
                    list.push(item);
                }
            }
        }

        *supply = new_supply;
        Ok(())
    }
}

impl<S: KeyValueStore> UtxoIndexApi for UtxoIndex<S> {
    fn get_utxos_by_script(&self, script_public_key: &ScriptPublicKey) -> Vec<IndexedUtxoEntry> {
        let Ok(guard) = self.by_script.read() else {
            return Vec::new();
        };
        guard
            .get(script_public_key)
            .map(|bucket| {
                bucket
                    .iter()
                    .map(|(&outpoint, entry)| IndexedUtxoEntry {
                        outpoint,
                        entry: entry.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn get_circulating_supply(&self) -> u64 {
        self.circulating_supply.read().map(|g| *g).unwrap_or(0)
    }

    fn get_tx_history_by_script(
        &self,
        script_public_key: &ScriptPublicKey,
        limit: usize,
        offset: usize,
    ) -> (u64, Vec<IndexedTxHistoryEntry>) {
        let Ok(guard) = self.tx_history.read() else {
            return (0, Vec::new());
        };
        let Some(list) = guard.get(script_public_key) else {
            return (0, Vec::new());
        };
        let total = list.len() as u64;
        let page = list
            .iter()
            .rev()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect();
        (total, page)
    }
}
