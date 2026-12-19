//! WASM hashing helpers.

use jio_hashes::Hash;

use crate::hashing::header::hash;
use crate::header::Header;

/// Computes the canonical [`Hash`] of a block [`Header`] for WASM callers.
pub fn header_hash(header: &Header) -> Hash {
    hash(header)
}

/// Computes the lowercase hexadecimal header hash string for WASM callers.
pub fn header_hash_hex(header: &Header) -> String {
    hash(header).to_string()
}
