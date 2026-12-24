use std::sync::Arc;

use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::db::{KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_database::key::DbKey;
use jio_database::registry::DatabaseStorePrefixes;

use crate::stores::indexed_utxos::IndexedUtxosStore;
use crate::stores::supply::SupplyStore;

#[derive(Debug)]
pub struct UtxoIndexStoreManager<S: KeyValueStore> {
    store: Arc<S>,
    pub supply: SupplyStore<S>,
    pub utxos: IndexedUtxosStore<S>,
}

impl<S: KeyValueStore> UtxoIndexStoreManager<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self {
            supply: SupplyStore::new(Arc::clone(&store)),
            utxos: IndexedUtxosStore::new(Arc::clone(&store)),
            store,
        }
    }

    /// Atomically persists UTXO removals, additions, and updated circulating supply in a single [`WriteBatch`].
    pub fn apply_batch(&self, diff: &UtxoDiff, new_supply: u64) -> Result<(), DbError> {
        let mut batch = WriteBatch::new();
        let utxo_prefix: Vec<u8> = DatabaseStorePrefixes::UtxoIndex.into();
        for outpoint in diff.remove.keys() {
            let op_key = borsh::to_vec(outpoint).map_err(|e| DbError::Backend(e.to_string()))?;
            let db_key = DbKey::new(&utxo_prefix, &op_key);
            batch.delete(db_key.as_bytes().to_vec());
        }
        for (outpoint, entry) in &diff.add {
            let op_key = borsh::to_vec(outpoint).map_err(|e| DbError::Backend(e.to_string()))?;
            let entry_val = borsh::to_vec(entry).map_err(|e| DbError::Backend(e.to_string()))?;
            let db_key = DbKey::new(&utxo_prefix, &op_key);
            batch.put(db_key.as_bytes().to_vec(), entry_val);
        }
        let supply_prefix: Vec<u8> = DatabaseStorePrefixes::CirculatingSupply.into();
        let supply_key = DbKey::new(&supply_prefix, b"circulating-supply");
        let supply_bytes =
            borsh::to_vec(&new_supply).map_err(|e| DbError::Backend(e.to_string()))?;
        batch.put(supply_key.as_bytes().to_vec(), supply_bytes);
        self.store.write_batch(batch)
    }
}
