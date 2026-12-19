//! Fluent transaction script builder.

/// Incrementally builds serialized script byte vectors.
#[derive(Debug, Default, Clone)]
pub struct ScriptBuilder {
    script: Vec<u8>,
}

impl ScriptBuilder {
    /// Creates an empty [`ScriptBuilder`].
    pub const fn new() -> Self {
        Self { script: Vec::new() }
    }

    /// Appends a single opcode byte.
    pub fn add_op(&mut self, op: u8) -> &mut Self {
        self.script.push(op);
        self
    }

    /// Appends a byte slice directly.
    pub fn add_data(&mut self, data: &[u8]) -> &mut Self {
        self.script.extend_from_slice(data);
        self
    }

    /// Consumes the builder and returns the raw script bytes.
    pub fn drain(self) -> Vec<u8> {
        self.script
    }
}
