//! Block mergeset acceptance data structures and `accepted_id_merkle_root` calculation.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use jio_merkle::calc_merkle_root;
use serde::{Deserialize, Serialize};

use crate::tx::TransactionId;

/// Record of a single accepted transaction inside a merged block.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct AcceptedTxEntry {
    /// Non-malleable transaction ID accepted during mergeset UTXO resolution.
    pub transaction_id: TransactionId,
    /// Full witness hash of the accepted transaction.
    pub accepted_tx_hash: Hash,
}

/// Acceptance metadata recorded per merged block in topological GHOSTDAG order.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct MergesetBlockAcceptanceData {
    /// Merged block hash.
    pub block_hash: Hash,
    /// Ordered transactions from `block_hash` that passed conflict/UTXO validation.
    pub accepted_transactions: Vec<AcceptedTxEntry>,
}

/// Complete acceptance data for a block's mergeset, used to derive `accepted_id_merkle_root`.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceData {
    /// Per-block acceptance entries ordered by GHOSTDAG mergeset order.
    pub mergeset_blocks: Vec<MergesetBlockAcceptanceData>,
}

impl AcceptanceData {
    /// Creates an [`AcceptanceData`] container from `mergeset_blocks`.
    pub fn new(mergeset_blocks: Vec<MergesetBlockAcceptanceData>) -> Self {
        Self { mergeset_blocks }
    }

    /// Iterates over all accepted [`TransactionId`]s across the mergeset in canonical order.
    pub fn accepted_tx_ids(&self) -> impl Iterator<Item = TransactionId> + '_ {
        self.mergeset_blocks
            .iter()
            .flat_map(|blk| blk.accepted_transactions.iter().map(|e| e.transaction_id))
    }

    /// Computes `Header::accepted_id_merkle_root` over all accepted transaction IDs in the mergeset.
    pub fn calc_accepted_id_merkle_root(&self) -> Hash {
        let ids: Vec<Hash> = self.accepted_tx_ids().collect();
        calc_merkle_root(&ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_id_merkle_root_is_order_sensitive() {
        let tx_a = Hash::from_u64_word(10);
        let tx_b = Hash::from_u64_word(20);

        let d1 = AcceptanceData::new(vec![MergesetBlockAcceptanceData {
            block_hash: Hash::from_u64_word(1),
            accepted_transactions: vec![
                AcceptedTxEntry {
                    transaction_id: tx_a,
                    accepted_tx_hash: tx_a,
                },
                AcceptedTxEntry {
                    transaction_id: tx_b,
                    accepted_tx_hash: tx_b,
                },
            ],
        }]);
        let d2 = AcceptanceData::new(vec![MergesetBlockAcceptanceData {
            block_hash: Hash::from_u64_word(1),
            accepted_transactions: vec![
                AcceptedTxEntry {
                    transaction_id: tx_b,
                    accepted_tx_hash: tx_b,
                },
                AcceptedTxEntry {
                    transaction_id: tx_a,
                    accepted_tx_hash: tx_a,
                },
            ],
        }]);

        assert_ne!(
            d1.calc_accepted_id_merkle_root(),
            d2.calc_accepted_id_merkle_root()
        );
    }
}
