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
    /// Transaction is not a coinbase transaction.
    NotCoinbase,
    /// Coinbase blue score does not match the expected value.
    UnexpectedBlueScore {
        /// Blue score decoded from the coinbase payload.
        got: u64,
        /// Expected blue score.
        expected: u64,
    },
    /// Summing coinbase reward outputs overflowed `u64`.
    RewardOverflow,
    /// Total coinbase output value exceeds the maximum allowed reward.
    RewardAboveMax {
        /// Total output value in sompi.
        got: u64,
        /// Maximum allowed reward in sompi.
        max: u64,
    },
    /// Target block time in microseconds is zero or does not evenly divide `1_000_000`.
    InvalidTargetBlockTimeUs(u64),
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
            Self::NotCoinbase => f.write_str("transaction is not a coinbase transaction"),
            Self::UnexpectedBlueScore { got, expected } => {
                write!(
                    f,
                    "coinbase blue score {got} does not match expected {expected}"
                )
            }
            Self::RewardOverflow => f.write_str("coinbase reward calculation overflowed u64"),
            Self::RewardAboveMax { got, max } => {
                write!(f, "coinbase reward {got} exceeds maximum allowed {max}")
            }
            Self::InvalidTargetBlockTimeUs(us) => {
                write!(
                    f,
                    "invalid target block time {us} us (must be non-zero and divide 1_000_000)"
                )
            }
        }
    }
}

impl std::error::Error for CoinbaseError {}
