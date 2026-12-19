//! UTXO entry collection representation and transaction application helpers.

use std::collections::BTreeMap;

use crate::tx::{PopulatedTransaction, Transaction, TransactionOutpoint, UtxoEntry};
use crate::utxo::utxo_error::UtxoError;

/// Outpoint-keyed ordered collection of unspent transaction outputs.
pub type UtxoCollection = BTreeMap<TransactionOutpoint, UtxoEntry>;

/// Helper operations on [`UtxoCollection`].
pub trait UtxoCollectionExtensions {
    /// Applies a validated [`Transaction`] to this UTXO collection in place.
    fn add_transaction(&mut self, tx: &Transaction, block_daa_score: u64) -> Result<(), UtxoError>;

    /// Resolves every input of `tx` from this UTXO collection.
    fn populate_tx<'a>(&self, tx: &'a Transaction) -> Result<PopulatedTransaction<'a>, UtxoError>;
}

impl UtxoCollectionExtensions for UtxoCollection {
    fn add_transaction(&mut self, tx: &Transaction, block_daa_score: u64) -> Result<(), UtxoError> {
        let mut removed = Vec::with_capacity(tx.inputs.len());
        if !tx.is_coinbase() {
            for input in &tx.inputs {
                if removed
                    .iter()
                    .any(|(op, _): &(TransactionOutpoint, UtxoEntry)| {
                        *op == input.previous_outpoint
                    })
                {
                    return Err(UtxoError::AlreadySpent(input.previous_outpoint));
                }
                let Some(entry) = self.remove(&input.previous_outpoint) else {
                    // Roll back partial removals on failure so collection remains consistent.
                    for (op, old) in removed {
                        self.insert(op, old);
                    }
                    return Err(UtxoError::MissingOutpoint(input.previous_outpoint));
                };
                removed.push((input.previous_outpoint, entry));
            }
        }

        let tx_id = tx.id();
        let is_coinbase = tx.is_coinbase();
        for (idx, output) in tx.outputs.iter().enumerate() {
            let outpoint = TransactionOutpoint::new(tx_id, idx as u32);
            if self.contains_key(&outpoint) {
                for (op, old) in removed {
                    self.insert(op, old);
                }
                for rollback_idx in 0..idx {
                    self.remove(&TransactionOutpoint::new(tx_id, rollback_idx as u32));
                }
                return Err(UtxoError::OutpointAlreadyExists(outpoint));
            }
            self.insert(
                outpoint,
                UtxoEntry::new(
                    output.value,
                    output.script_public_key.clone(),
                    block_daa_score,
                    is_coinbase,
                ),
            );
        }
        Ok(())
    }

    fn populate_tx<'a>(&self, tx: &'a Transaction) -> Result<PopulatedTransaction<'a>, UtxoError> {
        let mut entries = Vec::with_capacity(tx.inputs.len());
        for input in &tx.inputs {
            let entry = self
                .get(&input.previous_outpoint)
                .cloned()
                .ok_or(UtxoError::MissingOutpoint(input.previous_outpoint))?;
            entries.push(entry);
        }
        Ok(PopulatedTransaction::try_new(tx, entries)?)
    }
}
