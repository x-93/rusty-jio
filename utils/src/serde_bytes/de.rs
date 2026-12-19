//! Byte-slice hex deserialization helpers.

use crate::hex::{UtilsError, decode_hex};

/// Deserializes a hex string into bytes.
pub fn deserialize_hex(input: &str) -> Result<Vec<u8>, UtilsError> {
    decode_hex(input)
}
