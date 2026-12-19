//! Fixed-size byte array serialization.

use crate::hex::encode_hex;

/// Serializes a fixed-size byte array as hex.
pub fn serialize_fixed<const N: usize>(bytes: &[u8; N]) -> String {
    encode_hex(bytes)
}
