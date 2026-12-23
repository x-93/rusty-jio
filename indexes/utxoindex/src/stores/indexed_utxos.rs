use std::collections::BTreeMap;
use std::sync::Arc;

use borsh::BorshDeserialize;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;

pub type ScriptUtxoMap = BTreeMap<ScriptPublicKey, BTreeMap<TransactionOutpoint, UtxoEntry>>;

#[derive(Debug)]
pub struct IndexedUtxosStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> IndexedUtxosStore<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::UtxoIndex.into()),
        }
    }

    pub fn load_all(&self) -> Result<ScriptUtxoMap, DbError> {
        let mut by_script: ScriptUtxoMap = BTreeMap::new();
        for (raw_op, raw_entry) in self.access.scan()? {
            let op = TransactionOutpoint::try_from_slice(&raw_op)
                .map_err(|e| DbError::Backend(e.to_string()))?;
            let entry = UtxoEntry::try_from_slice(&raw_entry)
                .map_err(|e| DbError::Backend(e.to_string()))?;
            by_script
                .entry(entry.script_public_key.clone())
                .or_default()
                .insert(op, entry);
        }
        Ok(by_script)
    }

    pub fn put(&self, outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Result<(), DbError> {
        let op_key = borsh::to_vec(outpoint).map_err(|e| DbError::Backend(e.to_string()))?;
        let entry_val = borsh::to_vec(entry).map_err(|e| DbError::Backend(e.to_string()))?;
        self.access.write(&op_key, &entry_val)
    }

    pub fn delete(&self, outpoint: &TransactionOutpoint) -> Result<(), DbError> {
        let op_key = borsh::to_vec(outpoint).map_err(|e| DbError::Backend(e.to_string()))?;
        self.access.delete(&op_key)
    }
}
