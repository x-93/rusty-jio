//! Database helper utilities.

/// Encodes a `u64` identifier in big-endian byte order for lexicographical sorting.
pub const fn encode_u64_be(value: u64) -> [u8; 8] {
    value.to_be_bytes()
}
