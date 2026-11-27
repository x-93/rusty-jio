// utxo/utxo_diff.rs
//
// Represents the difference in UTXO state between two DAG points (additions vs. removals).

use super::utxo_collection::UtxoCollection;
use crate::tx::{TransactionOutpoint, UtxoEntry};
use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub trait ImmutableUtxoDiff {
    fn added(&self) -> &UtxoCollection;
    fn removed(&self) -> &UtxoCollection;
}

impl ImmutableUtxoDiff for UtxoDiff {
    fn added(&self) -> &UtxoCollection {
        &self.to_add
    }
    fn removed(&self) -> &UtxoCollection {
        &self.to_remove
    }
}

impl<T: ImmutableUtxoDiff> ImmutableUtxoDiff for &T {
    fn added(&self) -> &UtxoCollection {
        (*self).added()
    }
    fn removed(&self) -> &UtxoCollection {
        (*self).removed()
    }
}

impl<T: ImmutableUtxoDiff> ImmutableUtxoDiff for Arc<T> {
    fn added(&self) -> &UtxoCollection {
        self.as_ref().added()
    }
    fn removed(&self) -> &UtxoCollection {
        self.as_ref().removed()
    }
}

#[derive(
    Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct UtxoDiff {
    pub to_add: UtxoCollection,
    pub to_remove: UtxoCollection,
}

impl UtxoDiff {
    #[inline]
    pub fn new(to_add: UtxoCollection, to_remove: UtxoCollection) -> Self {
        Self { to_add, to_remove }
    }

    #[inline]
    pub fn add_entry(&mut self, outpoint: TransactionOutpoint, entry: UtxoEntry) {
        self.to_add.insert(outpoint, entry);
    }

    #[inline]
    pub fn remove_entry(&mut self, outpoint: TransactionOutpoint, entry: UtxoEntry) {
        self.to_remove.insert(outpoint, entry);
    }

    pub fn add_transaction<'a>(&mut self, tx: &crate::tx::ValidatedTransaction<'a>, daa_score: u64) -> Result<(), &'static str> {
        for (input, entry) in tx.tx.inputs.iter().zip(tx.entries.iter()) {
            self.remove_entry(input.previous_outpoint, entry.clone());
        }
        for (i, output) in tx.tx.outputs.iter().enumerate() {
            let outpoint = TransactionOutpoint::new(tx.id(), i as u32);
            let entry = UtxoEntry::new(output.value, output.script_public_key.clone(), daa_score, tx.tx.is_coinbase());
            self.add_entry(outpoint, entry);
        }
        Ok(())
    }

    #[inline]
    pub fn to_reversed(mut self) -> Self {
        std::mem::swap(&mut self.to_add, &mut self.to_remove);
        self
    }

    #[inline]
    pub fn as_reversed(&self) -> Self {
        Self {
            to_add: self.to_remove.clone(),
            to_remove: self.to_add.clone(),
        }
    }

    pub fn with_diff_in_place(&mut self, other: &Self) -> Result<(), &'static str> {
        for (outpoint, entry) in &other.to_add {
            if self.to_remove.remove(outpoint).is_none() {
                self.to_add.insert(*outpoint, entry.clone());
            }
        }
        for (outpoint, entry) in &other.to_remove {
            if self.to_add.remove(outpoint).is_none() {
                self.to_remove.insert(*outpoint, entry.clone());
            }
        }
        Ok(())
    }
}
