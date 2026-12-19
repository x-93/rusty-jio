//! WASM consensus error definitions.

use std::fmt;

/// Error wrapper for consensus WASM bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmConsensusError(pub String);

impl fmt::Display for WasmConsensusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WasmConsensusError {}
