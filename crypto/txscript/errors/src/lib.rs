//! Error types for `jio-txscript`.

use std::fmt;

/// Errors returned during script building, stack execution, or PQ signature verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxScriptError {
    /// Script exceeds maximum allowed length.
    ScriptTooLarge(usize),
    /// Stack element exceeds maximum byte length.
    ElementTooLarge(usize),
    /// Total stack byte budget exceeded.
    StackMemoryExceeded,
    /// Stack underflow during opcode execution.
    StackUnderflow,
    /// Invalid or unsupported script class.
    InvalidScript,
    /// Unknown or unsupported signature algorithm identifier.
    UnsupportedSignatureAlgorithm(u8),
    /// Public key byte length did not match the selected algorithm.
    InvalidPublicKeyLength {
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// Signature byte length did not match the selected algorithm.
    InvalidSignatureLength {
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// Cryptographic signature verification failed.
    SignatureVerificationFailed,
}

impl fmt::Display for TxScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ScriptTooLarge(len) => write!(f, "script exceeds max length: {len}"),
            Self::ElementTooLarge(len) => write!(f, "stack element exceeds max size: {len}"),
            Self::StackMemoryExceeded => f.write_str("script stack memory budget exceeded"),
            Self::StackUnderflow => f.write_str("script stack underflow"),
            Self::InvalidScript => f.write_str("invalid transaction script"),
            Self::UnsupportedSignatureAlgorithm(alg) => {
                write!(f, "unsupported signature algorithm id: {alg:#04x}")
            }
            Self::InvalidPublicKeyLength { expected, actual } => {
                write!(
                    f,
                    "invalid public key length: expected {expected}, got {actual}"
                )
            }
            Self::InvalidSignatureLength { expected, actual } => {
                write!(
                    f,
                    "invalid signature length: expected {expected}, got {actual}"
                )
            }
            Self::SignatureVerificationFailed => f.write_str("signature verification failed"),
        }
    }
}

impl std::error::Error for TxScriptError {}
