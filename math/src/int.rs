//! Signed fixed-width integer helpers.

use crate::uint::U256;

/// Signed 256-bit integer represented as sign + magnitude.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct I256 {
    /// Non-negative magnitude.
    pub magnitude: U256,
    /// `true` when strictly negative.
    pub negative: bool,
}

impl I256 {
    /// Additive identity (`0`).
    pub const ZERO: Self = Self {
        magnitude: U256::ZERO,
        negative: false,
    };

    /// Constructs a signed [`I256`] from an `i64`.
    pub const fn from_i64(value: i64) -> Self {
        Self {
            magnitude: U256::from_u64(value.unsigned_abs()),
            negative: value < 0,
        }
    }
}
