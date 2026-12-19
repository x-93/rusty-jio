//! Fixed-size byte slice reference deserialization.

use crate::hex::{UtilsError, decode_hex};

/// Deserializes a hex string into bytes.
pub fn deserialize_fixed_ref(input: &str) -> Result<Vec<u8>, UtilsError> {
    decode_hex(input)
}
