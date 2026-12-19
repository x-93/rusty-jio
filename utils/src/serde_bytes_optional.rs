//! Optional byte-slice serialization helpers.

use crate::hex::{UtilsError, decode_hex, encode_hex};

/// Encodes optional bytes as optional hex string.
pub fn encode_optional_hex(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(encode_hex)
}

/// Decodes an optional hex string into optional bytes.
pub fn decode_optional_hex(input: Option<&str>) -> Result<Option<Vec<u8>>, UtilsError> {
    input.map(decode_hex).transpose()
}
