//! Index processor applying consensus UTXO diffs to [`UtxoIndex`].

use std::sync::Arc;

use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_utxoindex::UtxoIndex;

/// Coordinates [`UtxoIndex`] updates from consensus virtual chain transitions.
#[derive(Debug)]
pub struct IndexProcessor<S: KeyValueStore> {
    utxo_index: Arc<UtxoIndex<S>>,
}

impl<S: KeyValueStore> IndexProcessor<S> {
    /// Creates an [`IndexProcessor`] wrapping `utxo_index`.
    pub const fn new(utxo_index: Arc<UtxoIndex<S>>) -> Self {
        Self { utxo_index }
    }

    /// Applies `diff` to the underlying [`UtxoIndex`].
    pub fn process_utxo_diff(&self, diff: &UtxoDiff) -> Result<(), DbError> {
        self.utxo_index.apply_utxo_diff(diff)
    }

    /// Returns the managed [`UtxoIndex`].
    pub const fn utxo_index(&self) -> &Arc<UtxoIndex<S>> {
        &self.utxo_index
    }
}
