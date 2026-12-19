//! Keyed set collection accessor helpers.

use crate::db::KeyValueStore;
use crate::errors::DbError;

/// Minimal membership helper for keyed sets.
pub fn has_member<S: KeyValueStore>(store: &S, key: &[u8]) -> Result<bool, DbError> {
    store.contains(key)
}
