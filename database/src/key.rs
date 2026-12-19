//! Prefixed database key construction.

/// Composite key pairing a store prefix with an entry suffix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbKey {
    bytes: Vec<u8>,
}

impl DbKey {
    /// Creates a [`DbKey`] from a prefix and key suffix.
    pub fn new(prefix: &[u8], suffix: &[u8]) -> Self {
        let mut bytes = Vec::with_capacity(prefix.len() + suffix.len());
        bytes.extend_from_slice(prefix);
        bytes.extend_from_slice(suffix);
        Self { bytes }
    }

    /// Returns the raw key bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}
