use crate::tx::{TransactionOutpoint, UtxoEntry};
use crate::utxo::utxo_diff::UtxoDiff;

pub trait UtxoView {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry>;
}

impl<V: UtxoView + ?Sized> UtxoView for &V {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        (**self).get(outpoint)
    }
}

impl UtxoView for super::utxo_collection::UtxoCollection {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        self.get(outpoint).cloned()
    }
}

pub struct ComposedUtxoView<'a, V: ?Sized, D> {
    view: &'a V,
    diff: D,
}

impl<'a, V: UtxoView + ?Sized, D: std::ops::Deref<Target = UtxoDiff>> UtxoView for ComposedUtxoView<'a, V, D> {
    fn get(&self, outpoint: &TransactionOutpoint) -> Option<UtxoEntry> {
        if let Some(entry) = self.diff.to_add.get(outpoint) {
            return Some(entry.clone());
        }
        if self.diff.to_remove.contains_key(outpoint) {
            return None;
        }
        self.view.get(outpoint)
    }
}

pub trait UtxoViewComposition {
    fn compose<'a, D: std::ops::Deref<Target = UtxoDiff>>(&'a self, diff: D) -> ComposedUtxoView<'a, Self, D> {
        ComposedUtxoView { view: self, diff }
    }
}

impl<V: UtxoView + ?Sized> UtxoViewComposition for V {}
