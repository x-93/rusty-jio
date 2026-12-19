//! Fixed-size byte array deserialization.

use crate::hex::{UtilsError, decode_hex};

/// Deserializes a hex string into a fixed-size byte array, returning `None` on length mismatch.
pub fn deserialize_fixed<const N: usize>(input: &str) -> Result<Option<[u8; N]>, UtilsError> {
    let bytes = decode_hex(input)?;
    Ok(bytes.try_into().ok())
}
