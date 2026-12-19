//! Full block representation, Merkle root verification, and memory estimation.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use jio_merkle::calc_merkle_root;
use jio_utils::mem_size::MemSizeEstimator;
use serde::{Deserialize, Serialize};

use crate::hashing;
use crate::header::Header;
use crate::tx::Transaction;

/// A full block consisting of a [`Header`] and its ordered [`Transaction`] list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    /// Block header.
    pub header: Header,
    /// Ordered transactions included in the block (index 0 is coinbase when non-empty).
    pub transactions: Vec<Transaction>,
}

impl Block {
    /// Creates a [`Block`] from `header` and `transactions`.
    pub fn new(header: Header, transactions: Vec<Transaction>) -> Self {
        Self {
            header,
            transactions,
        }
    }

    /// Creates a header-only [`Block`] with an empty transaction list.
    pub fn from_header(header: Header) -> Self {
        Self {
            header,
            transactions: Vec::new(),
        }
    }

    /// WARNING: To be used for test purposes only.
    pub fn from_precomputed_hash(hash: Hash, parents: Vec<Hash>) -> Self {
        Self {
            header: Header::from_precomputed_hash(hash, parents),
            transactions: Vec::new(),
        }
    }

    /// Returns the cached block header [`Hash`].
    pub const fn hash(&self) -> Hash {
        self.header.hash
    }

    /// Returns `true` if this block carries no transaction body.
    pub fn is_header_only(&self) -> bool {
        self.transactions.is_empty()
    }

    /// Computes the witness-committing transaction Merkle root over `self.transactions`.
    pub fn calc_tx_merkle_root(&self) -> Hash {
        let tx_hashes: Vec<Hash> = self.transactions.iter().map(hashing::tx::hash).collect();
        calc_merkle_root(&tx_hashes)
    }

    /// Verifies that `header.hash_merkle_root` matches [`Self::calc_tx_merkle_root`]
    /// (always `false` if body is present and root mismatches; returns `true` for empty body
    /// only when `hash_merkle_root == Hash::ZERO`).
    pub fn verify_merkle_root(&self) -> bool {
        self.calc_tx_merkle_root() == self.header.hash_merkle_root
    }
}

impl MemSizeEstimator for Block {
    fn estimate_mem_bytes(&self) -> usize {
        self.header.estimate_mem_bytes()
            + size_of::<Vec<Transaction>>()
            + self
                .transactions
                .iter()
                .map(MemSizeEstimator::estimate_mem_bytes)
                .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{BLOCK_VERSION, TX_VERSION};
    use crate::subnets::SubnetworkId;

    #[test]
    fn block_merkle_root_verification_detects_tampering() {
        let tx = Transaction::new(
            TX_VERSION,
            Vec::new(),
            Vec::new(),
            0,
            SubnetworkId::COINBASE,
            0,
            vec![1, 2, 3],
        );
        let merkle = calc_merkle_root(&[hashing::tx::hash(&tx)]);
        let header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::ZERO]],
            merkle,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            0,
            0.into(),
            0,
            Hash::ZERO,
        );
        let mut block = Block::new(header, vec![tx]);
        assert!(block.verify_merkle_root());
        assert!(!block.is_header_only());

        block.transactions[0].payload.push(0xff);
        assert!(!block.verify_merkle_root());
    }
}
