//! Consensus Merkle root helpers.

pub use jio_merkle::calc_merkle_root;

use crate::{hashing, tx::Transaction};
use jio_hashes::Hash;

/// Computes the transaction hash Merkle root for an iterator of transactions.
pub fn calc_hash_merkle_root<'a>(
    txs: impl Iterator<Item = &'a Transaction>,
    _include_witness: bool,
) -> Hash {
    let hashes: Vec<Hash> = txs.map(hashing::tx::hash).collect();
    calc_merkle_root(&hashes)
}
