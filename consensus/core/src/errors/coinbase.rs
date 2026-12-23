//! Coinbase validation error types.

use std::fmt;

/// Result alias for coinbase validation operations.
pub type CoinbaseResult<T> = Result<T, CoinbaseError>;

/// Errors produced when validating or decoding a coinbase transaction payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoinbaseError {
    /// Coinbase payload is shorter than the fixed header fields.
    PayloadTooShort {
        /// Actual byte length found.
        actual: usize,
        /// Minimum expected byte length.
        min: usize,
    },
    /// Coinbase payload exceeds the allowed size limit.
    PayloadTooLarge {
        /// Actual byte length found.
        actual: usize,
        /// Maximum allowed byte length.
        max: usize,
    },
    /// Declared script public key length exceeds remaining payload bytes.
    InvalidScriptLength {
        /// Declared script byte length.
        declared: usize,
        /// Remaining payload bytes available.
        remaining: usize,
    },
    /// Script public key length exceeds network maximum.
    PayloadScriptPublicKeyLenAboveMax(usize, u8),
    /// Coinbase payload length is below minimum header length.
    PayloadLenBelowMin(usize, usize),
    /// Coinbase payload length exceeds maximum allowed length.
    PayloadLenAboveMax(usize, usize),
    /// Coinbase payload is too short to contain the declared script public key.
    PayloadCantContainScriptPublicKey(usize, usize),
}

impl fmt::Display for CoinbaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooShort { actual, min } => {
                write!(f, "coinbase payload length {actual} is less than {min}")
            }
            Self::PayloadTooLarge { actual, max } => {
                write!(f, "coinbase payload length {actual} exceeds maximum {max}")
            }
            Self::InvalidScriptLength {
                declared,
                remaining,
            } => write!(
                f,
                "coinbase script length {declared} exceeds remaining {remaining} bytes"
            ),
            Self::PayloadScriptPublicKeyLenAboveMax(actual, max) => write!(
                f,
                "coinbase script public key length {actual} exceeds maximum {max}"
            ),
            Self::PayloadLenBelowMin(actual, min) => {
                write!(f, "coinbase payload length {actual} is below minimum {min}")
            }
            Self::PayloadLenAboveMax(actual, max) => {
                write!(f, "coinbase payload length {actual} exceeds maximum {max}")
            }
            Self::PayloadCantContainScriptPublicKey(actual, needed) => write!(
                f,
                "coinbase payload length {actual} cannot contain script public key requiring {needed} bytes"
            ),
        }
    }
}

impl std::error::Error for CoinbaseError {}
