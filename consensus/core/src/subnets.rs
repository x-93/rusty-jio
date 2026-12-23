//! Subnetwork identifiers.

use std::fmt;
use std::str::FromStr;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_utils::hex::{UtilsError, decode_hex, encode_hex};
use serde::{Deserialize, Serialize};

/// Byte length of a [`SubnetworkId`].
pub const SUBNETWORK_ID_SIZE: usize = 20;

/// Coinbase subnetwork identifier constant.
pub const SUBNETWORK_ID_COINBASE: SubnetworkId = SubnetworkId::COINBASE;

/// Errors raised when parsing or converting a [`SubnetworkId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubnetworkConversionError {
    /// Byte slice length did not equal [`SUBNETWORK_ID_SIZE`].
    InvalidLength(usize),
    /// Hex string decoding failed.
    InvalidHex(UtilsError),
}

impl fmt::Display for SubnetworkConversionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLength(len) => {
                write!(
                    f,
                    "invalid subnetwork id byte length {len}, expected {SUBNETWORK_ID_SIZE}"
                )
            }
            Self::InvalidHex(err) => write!(f, "invalid subnetwork id hex: {err}"),
        }
    }
}

impl std::error::Error for SubnetworkConversionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidHex(err) => Some(err),
            Self::InvalidLength(_) => None,
        }
    }
}

impl From<UtilsError> for SubnetworkConversionError {
    fn from(value: UtilsError) -> Self {
        Self::InvalidHex(value)
    }
}

/// 20-byte subnetwork identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub struct SubnetworkId([u8; SUBNETWORK_ID_SIZE]);

impl SubnetworkId {
    /// Native subnetwork identifier (all zeros).
    pub const NATIVE: Self = Self([0_u8; SUBNETWORK_ID_SIZE]);

    /// Coinbase subnetwork identifier (`0x01 || 0x00..`).
    pub const COINBASE: Self = Self([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);

    /// Subnetwork registry identifier (`0x02 || 0x00..`).
    pub const REGISTRY: Self = Self([2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);

    /// Constructs a [`SubnetworkId`] from a fixed 20-byte array.
    pub const fn from_bytes(bytes: [u8; SUBNETWORK_ID_SIZE]) -> Self {
        Self(bytes)
    }

    /// Parses a [`SubnetworkId`] from an exact 20-byte slice.
    pub fn from_slice(slice: &[u8]) -> Result<Self, SubnetworkConversionError> {
        let bytes: [u8; SUBNETWORK_ID_SIZE] = slice
            .try_into()
            .map_err(|_| SubnetworkConversionError::InvalidLength(slice.len()))?;
        Ok(Self(bytes))
    }

    /// Returns the underlying 20-byte array.
    pub const fn as_bytes(&self) -> &[u8; SUBNETWORK_ID_SIZE] {
        &self.0
    }

    /// Returns `true` if this is the native subnetwork (`NATIVE`).
    pub fn is_native(&self) -> bool {
        *self == Self::NATIVE
    }

    /// Returns `true` if this is a built-in consensus subnetwork (`NATIVE`, `COINBASE`, or `REGISTRY`).
    pub fn is_builtin(&self) -> bool {
        *self == Self::NATIVE || *self == Self::COINBASE || *self == Self::REGISTRY
    }
}

impl AsRef<[u8]> for SubnetworkId {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for SubnetworkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&encode_hex(&self.0))
    }
}

impl FromStr for SubnetworkId {
    type Err = SubnetworkConversionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let decoded = decode_hex(s)?;
        Self::from_slice(&decoded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnetwork_builtin_and_hex_roundtrip() {
        assert!(SubnetworkId::NATIVE.is_native());
        assert!(SubnetworkId::NATIVE.is_builtin());
        assert!(SubnetworkId::COINBASE.is_builtin());
        assert!(SubnetworkId::REGISTRY.is_builtin());

        let hex = SubnetworkId::COINBASE.to_string();
        assert_eq!(SubnetworkId::from_str(&hex), Ok(SubnetworkId::COINBASE));
        assert!(matches!(
            SubnetworkId::from_slice(&[1, 2, 3]),
            Err(SubnetworkConversionError::InvalidLength(3))
        ));
    }
}
