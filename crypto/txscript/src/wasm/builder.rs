//! WASM script builder wrappers.

use crate::script_builder::ScriptBuilder;

/// Creates an empty [`ScriptBuilder`].
pub fn new_builder() -> ScriptBuilder {
    ScriptBuilder::new()
}
