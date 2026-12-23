use std::sync::Arc;

use jio_database::db::KeyValueStore;

use crate::stores::indexed_utxos::IndexedUtxosStore;
use crate::stores::supply::SupplyStore;

#[derive(Debug)]
pub struct UtxoIndexStoreManager<S: KeyValueStore> {
    pub supply: SupplyStore<S>,
    pub utxos: IndexedUtxosStore<S>,
}

impl<S: KeyValueStore> UtxoIndexStoreManager<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self {
            supply: SupplyStore::new(Arc::clone(&store)),
            utxos: IndexedUtxosStore::new(store),
        }
    }
}
