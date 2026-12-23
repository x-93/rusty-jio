use std::sync::Arc;

use borsh::BorshDeserialize;
use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;

const SUPPLY_KEY: &[u8] = b"circulating-supply";

#[derive(Debug)]
pub struct SupplyStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> SupplyStore<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::CirculatingSupply.into()),
        }
    }

    pub fn load(&self) -> Result<u64, DbError> {
        match self.access.read(SUPPLY_KEY)? {
            Some(raw) => u64::try_from_slice(&raw).map_err(|e| DbError::Backend(e.to_string())),
            None => Ok(0),
        }
    }

    pub fn save(&self, supply: u64) -> Result<(), DbError> {
        let bytes = borsh::to_vec(&supply).map_err(|e| DbError::Backend(e.to_string()))?;
        self.access.write(SUPPLY_KEY, &bytes)
    }
}
