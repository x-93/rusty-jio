//! Test block builder for virtual processor tests.

use jio_consensus_core::{block::Block, constants::BLOCK_VERSION, header::Header};
use jio_hashes::Hash;

/// Builds a minimal test [`Block`] referencing `parents`.
pub fn build_test_block(parents: Vec<Hash>, nonce: u64) -> Block {
    Block {
        header: Header::new_finalized(
            BLOCK_VERSION,
            vec![parents],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            nonce,
            0,
            0.into(),
            0,
            Hash::ZERO,
        ),
        transactions: Vec::new(),
    }
}
