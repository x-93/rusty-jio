//! Result type for `jio-consensus-wasm`.

use crate::error::WasmConsensusError;

/// WASM consensus result alias.
pub type Result<T> = std::result::Result<T, WasmConsensusError>;
