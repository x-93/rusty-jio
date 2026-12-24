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

    /// Appends a data push with standard length-prefix opcode framing.
    pub fn add_data(&mut self, data: &[u8]) -> &mut Self {
        let len = data.len();
        if len == 0 {
            self.script.push(0x00); // OP_0
        } else if len <= 75 {
            self.script.push(len as u8);
            self.script.extend_from_slice(data);
        } else if len <= usize::from(u8::MAX) {
            self.script.push(0x4c); // OP_PUSHDATA1
            self.script.push(len as u8);
            self.script.extend_from_slice(data);
        } else if len <= usize::from(u16::MAX) {
            self.script.push(0x4d); // OP_PUSHDATA2
            self.script.extend_from_slice(&(len as u16).to_le_bytes());
            self.script.extend_from_slice(data);
        } else {
            self.script.push(0x4e); // OP_PUSHDATA4
            self.script.extend_from_slice(&(len as u32).to_le_bytes());
            self.script.extend_from_slice(data);
        }
        self
    }

    /// Consumes the builder and returns the raw script bytes.
    pub fn drain(self) -> Vec<u8> {
        self.script
    }
}
