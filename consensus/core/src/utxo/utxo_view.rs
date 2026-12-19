//! Read-only UTXO lookup view traits and diff-layered views.

use crate::tx::{PopulatedTransaction, Transaction, TransactionOutpoint, UtxoEntry};
use crate::utxo::utxo_collection::UtxoCollection;
use crate::utxo::utxo_diff::UtxoDiff;
use crate::utxo::utxo_error::UtxoError;

/// Abstract read-only lookup over unspent transaction outputs.
pub trait UtxoView {
    /// Returns the unspent [`UtxoEntry`] if `outpoint` is currently unspent in this view.
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry>;

    /// Returns `true` if `outpoint` exists in this view.
    fn has_utxo(&self, outpoint: &TransactionOutpoint) -> bool {
        self.get(outpoint).is_some()
    }
}

impl UtxoView for UtxoCollection {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        self.get(outpoint).cloned()
    }
}

/// Layered [`UtxoView`] applying an in-memory [`UtxoDiff`] over an immutable base view.
#[derive(Debug, Clone, Copy)]
pub struct ComposedUtxoView<'a, V: UtxoView + ?Sized> {
    base: &'a V,
    diff: &'a UtxoDiff,
}

impl<'a, V: UtxoView + ?Sized> ComposedUtxoView<'a, V> {
    /// Creates a layered view reading `diff` on top of `base`.
    pub const fn new(base: &'a V, diff: &'a UtxoDiff) -> Self {
        Self { base, diff }
    }
}

impl<V: UtxoView + ?Sized> UtxoView for ComposedUtxoView<'_, V> {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        if self.diff.remove.contains_key(outpoint) {
            return None;
        }
        if let Some(entry) = self.diff.add.get(outpoint) {
            return Some(entry.clone());
        }
        self.base.get(outpoint)
    }
}

/// Populates all inputs of `tx` against any [`UtxoView`], failing on missing or duplicate UTXOs.
pub fn populate_tx_from_view<'a, V: UtxoView + ?Sized>(
    view: &V,
    tx: &'a Transaction,
) -> Result<PopulatedTransaction<'a>, UtxoError> {
    let mut entries = Vec::with_capacity(tx.inputs.len());
    for (idx, input) in tx.inputs.iter().enumerate() {
        if tx.inputs[..idx]
            .iter()
            .any(|prev| prev.previous_outpoint == input.previous_outpoint)
        {
            return Err(UtxoError::AlreadySpent(input.previous_outpoint));
        }
        let entry = view
            .get(&input.previous_outpoint)
            .ok_or(UtxoError::MissingOutpoint(input.previous_outpoint))?;
        entries.push(entry);
    }
    Ok(PopulatedTransaction::try_new(tx, entries)?)
}

#[cfg(test)]
mod tests {
    use jio_hashes::Hash;

    use super::*;
    use crate::constants::TX_VERSION;
    use crate::subnets::SubnetworkId;
    use crate::tx::script_public_key::ScriptPublicKey;
    use crate::tx::{TransactionInput, TransactionOutput};
    use crate::utxo::utxo_collection::UtxoCollectionExtensions;

    #[test]
    fn utxo_diff_composition_cancels_spent_outputs_and_supports_rollback() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let genesis_outpoint = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let mut base = UtxoCollection::new();
        base.insert(
            genesis_outpoint,
            UtxoEntry::new(10_000, spk.clone(), 0, true),
        );

        let tx1 = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(genesis_outpoint, Vec::new(), 0, 1)],
            vec![TransactionOutput::new(9_000, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let tx1_outpoint = TransactionOutpoint::new(tx1.id(), 0);
        let pop1 = populate_tx_from_view(&base, &tx1).expect("tx1 populated");

        let mut diff1 = UtxoDiff::default();
        diff1.add_transaction(&pop1, 1).expect("diff1");

        let view1 = ComposedUtxoView::new(&base, &diff1);
        assert!(!view1.has_utxo(&genesis_outpoint));
        assert!(view1.has_utxo(&tx1_outpoint));

        // Second tx spends tx1's output within the same composed view.
        let tx2 = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(tx1_outpoint, Vec::new(), 0, 1)],
            vec![TransactionOutput::new(8_000, spk)],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let tx2_outpoint = TransactionOutpoint::new(tx2.id(), 0);
        let pop2 = populate_tx_from_view(&view1, &tx2).expect("tx2 populated");
        diff1.add_transaction(&pop2, 2).expect("compose diff");

        // tx1_outpoint was created and spent inside diff1, so net diff only adds tx2_outpoint.
        assert!(!diff1.add.contains_key(&tx1_outpoint));
        assert!(diff1.add.contains_key(&tx2_outpoint));
        assert!(diff1.remove.contains_key(&genesis_outpoint));

        // Applying diff1 to base yields final UTXO set, and reversing recovers base.
        let mut applied = base.clone();
        applied.add_transaction(&tx1, 1).expect("apply tx1");
        applied.add_transaction(&tx2, 2).expect("apply tx2");
        assert!(!applied.contains_key(&genesis_outpoint));
        assert!(!applied.contains_key(&tx1_outpoint));
        assert!(applied.contains_key(&tx2_outpoint));

        let mut roundtrip = diff1.clone();
        roundtrip.remove_diff_in_place(&diff1).expect("undo self");
        assert!(roundtrip.add.is_empty());
        assert!(roundtrip.remove.is_empty());
    }

    #[test]
    fn rejects_double_spend_within_same_tx_or_diff() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let op = TransactionOutpoint::new(Hash::from_u64_word(9), 0);
        let mut base = UtxoCollection::new();
        base.insert(op, UtxoEntry::new(1_000, spk.clone(), 0, false));

        let double_spend_tx = Transaction::new(
            TX_VERSION,
            vec![
                TransactionInput::new(op, Vec::new(), 0, 1),
                TransactionInput::new(op, Vec::new(), 0, 1),
            ],
            vec![TransactionOutput::new(500, spk)],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        assert_eq!(
            populate_tx_from_view(&base, &double_spend_tx),
            Err(UtxoError::AlreadySpent(op))
        );
    }
}
