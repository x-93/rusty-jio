//! Byte-slice hex serialization helpers.

use crate::hex::encode_hex;

/// Serializes a byte slice to a hex string.
pub fn serialize_hex(bytes: &[u8]) -> String {
    encode_hex(bytes)
}
