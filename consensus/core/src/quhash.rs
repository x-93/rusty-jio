//! Consensus post-quantum UTXO commitment (`QuHash`) helpers.

use jio_hashes::{Hash, HasherBase, QuHashElementHash};
pub use jio_quhash::{QuHash, QuHashError, QuHashSnapshot, QueueSlot};

use crate::tx::{TransactionOutpoint, UtxoEntry};
use crate::utxo::utxo_diff::UtxoDiff;

/// Computes the canonical 256-bit element digest for `(outpoint, entry)` under `QuHashElementHash`.
pub fn calc_utxo_entry_digest(outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Hash {
    let mut hasher = QuHashElementHash::new();
    hasher
        .update(outpoint.transaction_id)
        .update(outpoint.index.to_le_bytes())
        .update(entry.amount.to_le_bytes())
        .update(entry.script_public_key.version.to_le_bytes())
        .update((entry.script_public_key.len() as u64).to_le_bytes())
        .update(entry.script_public_key.script())
        .update(entry.block_daa_score.to_le_bytes())
        .update([u8::from(entry.is_coinbase)]);
    hasher.finalize()
}

/// Consensus UTXO extensions for [`QuHash`].
pub trait UtxoQuHashExtensions {
    /// Inserts a UTXO `(outpoint, entry)` into the authenticated queue commitment.
    fn add_utxo(
        &mut self,
        outpoint: &TransactionOutpoint,
        entry: &UtxoEntry,
    ) -> Result<Hash, QuHashError>;

    /// Removes a spent UTXO `(outpoint, entry)` from the authenticated queue commitment.
    fn remove_utxo(
        &mut self,
        outpoint: &TransactionOutpoint,
        entry: &UtxoEntry,
    ) -> Result<(), QuHashError>;

    /// Applies an entire [`UtxoDiff`] deterministically (removals before additions in `BTreeMap` order).
    fn apply_utxo_diff(&mut self, diff: &UtxoDiff) -> Result<(), QuHashError>;
}

impl UtxoQuHashExtensions for QuHash {
    fn add_utxo(
        &mut self,
        outpoint: &TransactionOutpoint,
        entry: &UtxoEntry,
    ) -> Result<Hash, QuHashError> {
        let digest = calc_utxo_entry_digest(outpoint, entry);
        self.insert_digest(digest)?;
        Ok(digest)
    }

    fn remove_utxo(
        &mut self,
        outpoint: &TransactionOutpoint,
        entry: &UtxoEntry,
    ) -> Result<(), QuHashError> {
        let digest = calc_utxo_entry_digest(outpoint, entry);
        self.remove_digest(&digest)
    }

    fn apply_utxo_diff(&mut self, diff: &UtxoDiff) -> Result<(), QuHashError> {
        for (outpoint, entry) in &diff.remove {
            self.remove_utxo(outpoint, entry)?;
        }
        for (outpoint, entry) in &diff.add {
            self.add_utxo(outpoint, entry)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::TX_VERSION;
    use crate::subnets::SubnetworkId;
    use crate::tx::script_public_key::ScriptPublicKey;
    use crate::tx::{Transaction, TransactionInput, TransactionOutput};
    use crate::utxo::utxo_collection::UtxoCollection;
    use crate::utxo::utxo_view::populate_tx_from_view;

    #[test]
    fn quhash_commits_to_utxo_diff_and_verifies_snapshot() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let genesis_op = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let genesis_entry = UtxoEntry::new(50_000, spk.clone(), 0, true);

        let mut base = UtxoCollection::new();
        base.insert(genesis_op, genesis_entry.clone());

        let mut q = QuHash::new();
        q.add_utxo(&genesis_op, &genesis_entry)
            .expect("add genesis utxo");
        let root_before = q.finalize();

        let tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(genesis_op, Vec::new(), 0, 1)],
            vec![TransactionOutput::new(49_000, spk)],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let pop = populate_tx_from_view(&base, &tx).expect("populated");
        let mut diff = UtxoDiff::default();
        diff.add_transaction(&pop, 1).expect("diff");

        q.apply_utxo_diff(&diff).expect("apply diff");
        let root_after = q.finalize();
        assert_ne!(root_before, root_after);
        assert_eq!(q.len(), 1);

        let restored = QuHash::from_verified_snapshot(q.snapshot(), &root_after)
            .expect("IBD snapshot verifies");
        assert_eq!(restored.finalize(), root_after);
    }
}
