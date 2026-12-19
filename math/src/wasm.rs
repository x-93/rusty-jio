//! WASM compatibility helpers for `jio-math`.

use crate::uint::U256;

/// Formats a [`U256`] limb array into a little-endian byte vector for JS/WASM interop.
pub fn u256_to_vec(value: U256) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}
