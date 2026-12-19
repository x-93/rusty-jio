//! Incremental UTXO set diff representation and algebraic composition.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

use crate::tx::{TransactionOutpoint, UtxoEntry, VerifiableTransaction};
use crate::utxo::utxo_collection::UtxoCollection;
use crate::utxo::utxo_error::UtxoError;

/// Incremental additions and removals over a UTXO set (`add ∩ remove = ∅`).
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct UtxoDiff {
    /// Newly created UTXOs.
    pub add: UtxoCollection,
    /// Spent UTXOs (preserving original [`UtxoEntry`] for rollback/rebase).
    pub remove: UtxoCollection,
}

impl UtxoDiff {
    /// Creates a [`UtxoDiff`] verifying that `add` and `remove` are disjoint.
    pub fn try_new(add: UtxoCollection, remove: UtxoCollection) -> Result<Self, UtxoError> {
        for outpoint in add.keys() {
            if remove.contains_key(outpoint) {
                return Err(UtxoError::ConflictingDiff(*outpoint));
            }
        }
        Ok(Self { add, remove })
    }

    /// Returns a reversed diff (swapping `add` and `remove`) for rollback operations.
    pub fn reversed(&self) -> Self {
        Self {
            add: self.remove.clone(),
            remove: self.add.clone(),
        }
    }

    /// Returns a new [`UtxoDiff`] representing `self` followed sequentially by `other`.
    pub fn with_diff(&self, other: &Self) -> Result<Self, UtxoError> {
        let mut combined = self.clone();
        combined.with_diff_in_place(other)?;
        Ok(combined)
    }

    /// Applies `other` sequentially on top of `self`, canceling out intra-diff spend/create pairs.
    pub fn with_diff_in_place(&mut self, other: &Self) -> Result<(), UtxoError> {
        let mut staged = self.clone();

        for (outpoint, entry) in &other.remove {
            if staged.add.remove(outpoint).is_some() {
                continue;
            }
            if staged.remove.contains_key(outpoint) {
                return Err(UtxoError::AlreadySpent(*outpoint));
            }
            staged.remove.insert(*outpoint, entry.clone());
        }

        for (outpoint, entry) in &other.add {
            if let Some(removed_entry) = staged.remove.get(outpoint) {
                if removed_entry != entry {
                    return Err(UtxoError::ConflictingDiff(*outpoint));
                }
                staged.remove.remove(outpoint);
                continue;
            }
            if staged.add.contains_key(outpoint) {
                return Err(UtxoError::OutpointAlreadyExists(*outpoint));
            }
            staged.add.insert(*outpoint, entry.clone());
        }

        *self = staged;
        Ok(())
    }

    /// Undoes `other` from `self` (equivalent to applying `other.reversed()`).
    pub fn remove_diff_in_place(&mut self, other: &Self) -> Result<(), UtxoError> {
        self.with_diff_in_place(&other.reversed())
    }

    /// Rebases `self` onto `base_diff`, returning the delta from `base_diff` to `self`.
    pub fn rebased_with_diff(&self, base_diff: &Self) -> Result<Self, UtxoError> {
        let mut result = base_diff.reversed();
        result.with_diff_in_place(self)?;
        Ok(result)
    }

    /// Applies a [`VerifiableTransaction`] into this [`UtxoDiff`] at `block_daa_score`.
    pub fn add_transaction(
        &mut self,
        verifiable_tx: &impl VerifiableTransaction,
        block_daa_score: u64,
    ) -> Result<(), UtxoError> {
        let tx = verifiable_tx.tx();
        let mut tx_diff = Self::default();

        if !tx.is_coinbase() {
            let entries = verifiable_tx.entries();
            if entries.len() != tx.inputs.len() {
                return Err(UtxoError::Tx(
                    crate::errors::tx::TxError::MismatchedInputEntries,
                ));
            }
            for (input, entry) in tx.inputs.iter().zip(entries.iter()) {
                if tx_diff
                    .remove
                    .insert(input.previous_outpoint, entry.clone())
                    .is_some()
                {
                    return Err(UtxoError::AlreadySpent(input.previous_outpoint));
                }
            }
        }

        let tx_id = tx.id();
        let is_coinbase = tx.is_coinbase();
        for (idx, output) in tx.outputs.iter().enumerate() {
            let outpoint = TransactionOutpoint::new(tx_id, idx as u32);
            if tx_diff.remove.contains_key(&outpoint) {
                return Err(UtxoError::ConflictingDiff(outpoint));
            }
            if tx_diff
                .add
                .insert(
                    outpoint,
                    UtxoEntry::new(
                        output.value,
                        output.script_public_key.clone(),
                        block_daa_score,
                        is_coinbase,
                    ),
                )
                .is_some()
            {
                return Err(UtxoError::OutpointAlreadyExists(outpoint));
            }
        }

        self.with_diff_in_place(&tx_diff)
    }
}
