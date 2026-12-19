//! Fixed-size byte slice reference serialization.

use crate::hex::encode_hex;

/// Serializes a byte slice as hex.
pub fn serialize_fixed_ref(bytes: &[u8]) -> String {
    encode_hex(bytes)
}
