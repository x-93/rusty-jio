//! Result alias for `jio-txscript`.

use crate::error::TxScriptError;

/// Crate result type.
pub type Result<T> = std::result::Result<T, TxScriptError>;
