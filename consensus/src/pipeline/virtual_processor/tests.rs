//! Virtual processor unit tests.

use jio_hashes::Hash;

use super::test_block_builder::build_test_block;

#[test]
fn builds_block_with_expected_parents() {
    let block = build_test_block(vec![Hash::ZERO], 7);
    assert_eq!(block.header.nonce, 7);
}
