//! Headers selected tip store.

use std::sync::Arc;

use jio_database::access::DbAccess;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

const HEADERS_SELECTED_TIP_KEY: &[u8] = b"hst";

/// Persistent store tracking the current highest-blue-work header tip.
#[derive(Debug)]
pub struct DbHeadersSelectedTipStore<S: KeyValueStore> {
    access: DbAccess<S>,
}

impl<S: KeyValueStore> DbHeadersSelectedTipStore<S> {
    /// Creates a new [`DbHeadersSelectedTipStore`] over `store`.
    pub fn new(store: Arc<S>) -> Self {
        Self {
            access: DbAccess::new(store, DatabaseStorePrefixes::HeadersSelectedTip.into()),
        }
    }

    /// Sets the current headers selected tip.
    pub fn set(&self, tip: Hash) -> Result<(), DbError> {
        self.access
            .write(HEADERS_SELECTED_TIP_KEY, &encode_borsh(&tip)?)
    }

    /// Reads the current headers selected tip.
    pub fn get(&self) -> Result<Option<Hash>, DbError> {
        let Some(raw) = self.access.read(HEADERS_SELECTED_TIP_KEY)? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }
}
