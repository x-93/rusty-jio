//! Crate result type alias.

use crate::error::WalletKeyError;

/// Result type for `jio-wallet-keys`.
pub type Result<T> = std::result::Result<T, WalletKeyError>;
