//! Wallet key management error types.

use std::fmt;

/// Errors raised during key derivation, decoding, or signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalletKeyError {
    /// Post-quantum algorithms do not support non-hardened child derivation.
    NonHardenedPQNotSupported(u32),
    /// Derivation path syntax or segment is invalid.
    InvalidDerivationPath(String),
    /// Secret or public key byte length is invalid.
    InvalidKeyBytes,
    /// Cryptographic signing failed.
    SigningFailed,
}

impl fmt::Display for WalletKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonHardenedPQNotSupported(idx) => {
                write!(
                    f,
                    "non-hardened index {idx} is unsupported for post-quantum keys; use hardened derivation"
                )
            }
            Self::InvalidDerivationPath(path) => {
                write!(f, "invalid derivation path: {path}")
            }
            Self::InvalidKeyBytes => f.write_str("invalid key byte length or encoding"),
            Self::SigningFailed => f.write_str("key signing operation failed"),
        }
    }
}

impl std::error::Error for WalletKeyError {}
