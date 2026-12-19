//! Persistent script-indexed UTXO set and circulating supply index.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use borsh::BorshDeserialize;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_index_core::{IndexedUtxoEntry, UtxoIndexApi};

const SUPPLY_KEY: &[u8] = b"circulating-supply";

/// Persistent + in-memory UTXO index keyed by [`ScriptPublicKey`].
#[derive(Debug)]
pub struct UtxoIndex<S: KeyValueStore> {
    supply_access: DbAccess<S>,
    utxo_access: DbAccess<S>,
    by_script: RwLock<BTreeMap<ScriptPublicKey, BTreeMap<TransactionOutpoint, UtxoEntry>>>,
    circulating_supply: RwLock<u64>,
}

impl<S: KeyValueStore> UtxoIndex<S> {
    /// Creates a new [`UtxoIndex`] backed by `store`.
    pub fn new(store: Arc<S>) -> Result<Self, DbError> {
        let supply_access = DbAccess::new(
            Arc::clone(&store),
            DatabaseStorePrefixes::CirculatingSupply.into(),
        );
        let utxo_access = DbAccess::new(store, DatabaseStorePrefixes::UtxoIndex.into());

        let supply = match supply_access.read(SUPPLY_KEY)? {
            Some(raw) => u64::try_from_slice(&raw).map_err(|e| DbError::Backend(e.to_string()))?,
            None => 0,
        };

        let mut by_script: BTreeMap<ScriptPublicKey, BTreeMap<TransactionOutpoint, UtxoEntry>> =
            BTreeMap::new();
        for (raw_op, raw_entry) in utxo_access.scan()? {
            let op = TransactionOutpoint::try_from_slice(&raw_op)
                .map_err(|e| DbError::Backend(e.to_string()))?;
            let entry = UtxoEntry::try_from_slice(&raw_entry)
                .map_err(|e| DbError::Backend(e.to_string()))?;
            by_script
                .entry(entry.script_public_key.clone())
                .or_default()
                .insert(op, entry);
        }

        Ok(Self {
            supply_access,
            utxo_access,
            by_script: RwLock::new(by_script),
            circulating_supply: RwLock::new(supply),
        })
    }

    /// Applies an incremental virtual-chain [`UtxoDiff`] to the index and circulating supply.
    pub fn apply_utxo_diff(&self, diff: &UtxoDiff) -> Result<(), DbError> {
        let mut map = self.by_script.write().map_err(|_| DbError::LockPoisoned)?;
        let mut supply = self
            .circulating_supply
            .write()
            .map_err(|_| DbError::LockPoisoned)?;

        for (outpoint, entry) in &diff.remove {
            if let Some(bucket) = map.get_mut(&entry.script_public_key) {
                bucket.remove(outpoint);
                if bucket.is_empty() {
                    map.remove(&entry.script_public_key);
                }
            }
            let op_key = borsh::to_vec(outpoint).map_err(|e| DbError::Backend(e.to_string()))?;
            self.utxo_access.delete(&op_key)?;
            *supply = supply.saturating_sub(entry.amount);
        }

        for (outpoint, entry) in &diff.add {
            map.entry(entry.script_public_key.clone())
                .or_default()
                .insert(*outpoint, entry.clone());
            let op_key = borsh::to_vec(outpoint).map_err(|e| DbError::Backend(e.to_string()))?;
            let entry_val = borsh::to_vec(entry).map_err(|e| DbError::Backend(e.to_string()))?;
            self.utxo_access.write(&op_key, &entry_val)?;
            *supply = supply.saturating_add(entry.amount);
        }

        let supply_bytes = borsh::to_vec(&*supply).map_err(|e| DbError::Backend(e.to_string()))?;
        self.supply_access.write(SUPPLY_KEY, &supply_bytes)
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
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::Hash;
    use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
    use jio_database::db::MemoryStore;

    use super::*;

    #[test]
    fn utxo_index_tracks_balances_and_circulating_supply() {
        let store = Arc::new(MemoryStore::new());
        let index = UtxoIndex::new(store).expect("init index");

        let spk_a = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let spk_b = ScriptPublicKey::new(0, vec![0xbb; 34]);
        let op1 = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let op2 = TransactionOutpoint::new(Hash::from_u64_word(2), 0);

        let mut diff1 = UtxoDiff::default();
        diff1
            .add
            .insert(op1, UtxoEntry::new(50_000, spk_a.clone(), 1, true));
        diff1
            .add
            .insert(op2, UtxoEntry::new(25_000, spk_b.clone(), 1, false));
        index.apply_utxo_diff(&diff1).expect("apply diff1");

        assert_eq!(index.get_balance_by_script(&spk_a), 50_000);
        assert_eq!(index.get_balance_by_script(&spk_b), 25_000);
        assert_eq!(index.get_circulating_supply(), 75_000);

        let mut diff2 = UtxoDiff::default();
        diff2
            .remove
            .insert(op1, UtxoEntry::new(50_000, spk_a.clone(), 1, true));
        index.apply_utxo_diff(&diff2).expect("apply diff2");

        assert_eq!(index.get_balance_by_script(&spk_a), 0);
        assert_eq!(index.get_circulating_supply(), 25_000);
    }
}
