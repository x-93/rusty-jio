//! Fixed-width unsigned integer arithmetic.

use std::cmp::Ordering;
use std::fmt;

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// Errors returned by checked arithmetic operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathError {
    /// An arithmetic operation overflowed or underflowed.
    Overflow,
}

impl fmt::Display for MathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow => f.write_str("arithmetic overflow"),
        }
    }
}

impl std::error::Error for MathError {}

/// An unsigned 192-bit integer stored as three little-endian `u64` limbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, BorshSerialize, BorshDeserialize)]
pub struct Uint192(pub [u64; 3]);

impl Uint192 {
    /// The additive identity (`0`).
    pub const ZERO: Self = Self([0; 3]);

    /// The multiplicative identity (`1`).
    pub const ONE: Self = Self([1, 0, 0]);

    /// Constructs a [`Uint192`] from a `u64`.
    pub const fn from_u64(value: u64) -> Self {
        Self([value, 0, 0])
    }

    /// Returns `true` if all limbs are zero.
    pub const fn is_zero(&self) -> bool {
        self.0[0] == 0 && self.0[1] == 0 && self.0[2] == 0
    }

    /// Encodes this [`Uint192`] as 24 little-endian bytes.
    pub fn to_le_bytes(self) -> [u8; 24] {
        let mut bytes = [0_u8; 24];
        for (i, limb) in self.0.iter().enumerate() {
            bytes[i * 8..(i + 1) * 8].copy_from_slice(&limb.to_le_bytes());
        }
        bytes
    }

    /// Decodes a [`Uint192`] from 24 little-endian bytes.
    pub fn from_le_bytes(bytes: [u8; 24]) -> Self {
        let mut limbs = [0_u64; 3];
        for (i, limb) in limbs.iter_mut().enumerate() {
            let mut chunk = [0_u8; 8];
            chunk.copy_from_slice(&bytes[i * 8..(i + 1) * 8]);
            *limb = u64::from_le_bytes(chunk);
        }
        Self(limbs)
    }

    /// Encodes this [`Uint192`] as 24 big-endian bytes.
    pub fn to_be_bytes(self) -> [u8; 24] {
        let mut bytes = [0_u8; 24];
        for (i, limb) in self.0.iter().rev().enumerate() {
            bytes[i * 8..(i + 1) * 8].copy_from_slice(&limb.to_be_bytes());
        }
        bytes
    }

    /// Decodes a [`Uint192`] from 24 big-endian bytes.
    pub fn from_be_bytes(bytes: [u8; 24]) -> Self {
        let mut limbs = [0_u64; 3];
        for (i, limb) in limbs.iter_mut().rev().enumerate() {
            let mut chunk = [0_u8; 8];
            chunk.copy_from_slice(&bytes[i * 8..(i + 1) * 8]);
            *limb = u64::from_be_bytes(chunk);
        }
        Self(limbs)
    }

    /// Adds two [`Uint192`] values, returning `Err(MathError::Overflow)` on overflow.
    pub fn checked_add(self, rhs: Self) -> Result<Self, MathError> {
        let mut out = [0_u64; 3];
        let mut carry = false;
        for (i, dst) in out.iter_mut().enumerate() {
            let (sum1, c1) = self.0[i].overflowing_add(rhs.0[i]);
            let (sum2, c2) = sum1.overflowing_add(u64::from(carry));
            *dst = sum2;
            carry = c1 || c2;
        }
        if carry {
            Err(MathError::Overflow)
        } else {
            Ok(Self(out))
        }
    }

    /// Subtracts `rhs` from `self`, returning `Err(MathError::Overflow)` on underflow.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, MathError> {
        let mut out = [0_u64; 3];
        let mut borrow = false;
        for (i, dst) in out.iter_mut().enumerate() {
            let (diff1, b1) = self.0[i].overflowing_sub(rhs.0[i]);
            let (diff2, b2) = diff1.overflowing_sub(u64::from(borrow));
            *dst = diff2;
            borrow = b1 || b2;
        }
        if borrow {
            Err(MathError::Overflow)
        } else {
            Ok(Self(out))
        }
    }
}

impl From<u64> for Uint192 {
    fn from(value: u64) -> Self {
        Self::from_u64(value)
    }
}

impl Ord for Uint192 {
    fn cmp(&self, other: &Self) -> Ordering {
        for i in (0..3).rev() {
            match self.0[i].cmp(&other.0[i]) {
                Ordering::Equal => {}
                non_eq => return non_eq,
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for Uint192 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Uint192 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let be = self.to_be_bytes();
        let mut hex = [0_u8; 48];
        faster_hex::hex_encode(&be, &mut hex).map_err(|_| fmt::Error)?;
        let hex_str = std::str::from_utf8(&hex).map_err(|_| fmt::Error)?;
        f.write_str(hex_str)
    }
}

impl Serialize for Uint192 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.collect_str(self)
        } else {
            serializer.serialize_bytes(&self.to_le_bytes())
        }
    }
}

impl<'de> Deserialize<'de> for Uint192 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let s = <String as Deserialize>::deserialize(deserializer)?;
            let hex = s.strip_prefix("0x").unwrap_or(&s);
            if hex.len() > 48 {
                return Err(de::Error::custom("Uint192 hex exceeds 48 characters"));
            }
            let padded = if hex.len() < 48 {
                format!("{hex:0>48}")
            } else {
                hex.to_owned()
            };
            let mut be = [0_u8; 24];
            faster_hex::hex_decode(padded.as_bytes(), &mut be).map_err(de::Error::custom)?;
            Ok(Self::from_be_bytes(be))
        } else {
            let bytes = <[u8; 24] as Deserialize>::deserialize(deserializer)?;
            Ok(Self::from_le_bytes(bytes))
        }
    }
}

/// An unsigned 256-bit integer stored as four little-endian `u64` limbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, BorshSerialize, BorshDeserialize)]
pub struct U256([u64; 4]);

impl U256 {
    /// The additive identity (`0`).
    pub const ZERO: Self = Self([0; 4]);

    /// The multiplicative identity (`1`).
    pub const ONE: Self = Self([1, 0, 0, 0]);

    /// The maximum representable 256-bit value (`2^256 - 1`).
    pub const MAX: Self = Self([u64::MAX; 4]);

    /// Constructs a [`U256`] from a `u64`.
    pub const fn from_u64(value: u64) -> Self {
        Self([value, 0, 0, 0])
    }

    /// Returns `true` if all limbs are zero.
    pub const fn is_zero(&self) -> bool {
        self.0[0] == 0 && self.0[1] == 0 && self.0[2] == 0 && self.0[3] == 0
    }

    /// Returns the underlying little-endian `u64` limbs.
    pub const fn as_limbs(&self) -> &[u64; 4] {
        &self.0
    }

    /// Adds two [`U256`] values, returning `Err(MathError::Overflow)` on overflow.
    pub fn checked_add(self, rhs: Self) -> Result<Self, MathError> {
        let mut out = [0_u64; 4];
        let mut carry = false;
        for (i, dst) in out.iter_mut().enumerate() {
            let (sum1, c1) = self.0[i].overflowing_add(rhs.0[i]);
            let (sum2, c2) = sum1.overflowing_add(u64::from(carry));
            *dst = sum2;
            carry = c1 || c2;
        }
        if carry {
            Err(MathError::Overflow)
        } else {
            Ok(Self(out))
        }
    }

    /// Subtracts `rhs` from `self`, returning `Err(MathError::Overflow)` on underflow.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, MathError> {
        let mut out = [0_u64; 4];
        let mut borrow = false;
        for (i, dst) in out.iter_mut().enumerate() {
            let (diff1, b1) = self.0[i].overflowing_sub(rhs.0[i]);
            let (diff2, b2) = diff1.overflowing_sub(u64::from(borrow));
            *dst = diff2;
            borrow = b1 || b2;
        }
        if borrow {
            Err(MathError::Overflow)
        } else {
            Ok(Self(out))
        }
    }

    /// Encodes this [`U256`] as 32 little-endian bytes.
    pub fn to_le_bytes(self) -> [u8; 32] {
        let mut bytes = [0_u8; 32];
        for (i, limb) in self.0.iter().enumerate() {
            bytes[i * 8..(i + 1) * 8].copy_from_slice(&limb.to_le_bytes());
        }
        bytes
    }

    /// Decodes a [`U256`] from 32 little-endian bytes.
    pub fn from_le_bytes(bytes: [u8; 32]) -> Self {
        let mut limbs = [0_u64; 4];
        for (i, limb) in limbs.iter_mut().enumerate() {
            let mut chunk = [0_u8; 8];
            chunk.copy_from_slice(&bytes[i * 8..(i + 1) * 8]);
            *limb = u64::from_le_bytes(chunk);
        }
        Self(limbs)
    }

    /// Encodes this [`U256`] as 32 big-endian bytes.
    pub fn to_be_bytes(self) -> [u8; 32] {
        let mut bytes = [0_u8; 32];
        for (i, limb) in self.0.iter().rev().enumerate() {
            bytes[i * 8..(i + 1) * 8].copy_from_slice(&limb.to_be_bytes());
        }
        bytes
    }

    /// Decodes a [`U256`] from 32 big-endian bytes.
    pub fn from_be_bytes(bytes: [u8; 32]) -> Self {
        let mut limbs = [0_u64; 4];
        for (i, limb) in limbs.iter_mut().rev().enumerate() {
            let mut chunk = [0_u8; 8];
            chunk.copy_from_slice(&bytes[i * 8..(i + 1) * 8]);
            *limb = u64::from_be_bytes(chunk);
        }
        Self(limbs)
    }
}

impl Ord for U256 {
    fn cmp(&self, other: &Self) -> Ordering {
        for i in (0..4).rev() {
            match self.0[i].cmp(&other.0[i]) {
                Ordering::Equal => {}
                non_eq => return non_eq,
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for U256 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for U256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let be = self.to_be_bytes();
        let mut hex = [0_u8; 64];
        faster_hex::hex_encode(&be, &mut hex).map_err(|_| fmt::Error)?;
        let hex_str = std::str::from_utf8(&hex).map_err(|_| fmt::Error)?;
        f.write_str(hex_str)
    }
}

impl Serialize for U256 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.collect_str(self)
        } else {
            serializer.serialize_bytes(&self.to_le_bytes())
        }
    }
}

impl<'de> Deserialize<'de> for U256 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let s = <String as Deserialize>::deserialize(deserializer)?;
            let hex = s.strip_prefix("0x").unwrap_or(&s);
            if hex.len() > 64 {
                return Err(de::Error::custom("U256 hex exceeds 64 characters"));
            }
            let padded = if hex.len() < 64 {
                format!("{hex:0>64}")
            } else {
                hex.to_owned()
            };
            let mut be = [0_u8; 32];
            faster_hex::hex_decode(padded.as_bytes(), &mut be).map_err(de::Error::custom)?;
            Ok(Self::from_be_bytes(be))
        } else {
            let bytes = <[u8; 32] as Deserialize>::deserialize(deserializer)?;
            Ok(Self::from_le_bytes(bytes))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_sub_carry_across_limbs() {
        let max_low = U256([u64::MAX, 0, 0, 0]);
        let sum = max_low.checked_add(U256::ONE).expect("carry into limb 1");
        assert_eq!(sum, U256([0, 1, 0, 0]));
        assert_eq!(sum.checked_sub(U256::ONE), Ok(max_low));
    }

    #[test]
    fn overflow_and_underflow_are_reported() {
        let max = U256([u64::MAX; 4]);
        assert_eq!(max.checked_add(U256::ONE), Err(MathError::Overflow));
        assert_eq!(U256::ZERO.checked_sub(U256::ONE), Err(MathError::Overflow));
    }

    #[test]
    fn ordering_and_le_bytes_roundtrip() {
        let lo = U256([u64::MAX, 0, 0, 0]);
        let hi = U256([0, 1, 0, 0]);
        assert!(lo < hi);

        let value = U256([1, 2, 3, 4]);
        let bytes = value.to_le_bytes();
        assert_eq!(U256::from_le_bytes(bytes), value);
    }

    #[test]
    fn uint192_hex_and_borsh_roundtrip() {
        let val = Uint192([
            0x1234_5678_90ab_cfed,
            0xc0de_c0ff_eec0_ffee,
            0x1234_5678_90ab_cdef,
        ]);
        assert_eq!(
            val.to_string(),
            "1234567890abcdefc0dec0ffeec0ffee1234567890abcfed"
        );
        let bytes = borsh::to_vec(&val).expect("borsh encode");
        assert_eq!(bytes.len(), 24);
        let decoded = Uint192::try_from_slice(&bytes).expect("borsh decode");
        assert_eq!(decoded, val);
    }
}
