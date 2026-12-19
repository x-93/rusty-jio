//! Stored item serialization traits.

/// Marker trait for values persisted in the database.
pub trait DbItem {
    /// Encodes this item into bytes.
    fn encode(&self) -> Vec<u8>;
}
