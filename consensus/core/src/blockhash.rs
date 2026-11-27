use jio_hashes::Hash;
use std::sync::Arc;

/// An immutable, reference-counted collection of block hashes.
pub type BlockHashes = Arc<Vec<Hash>>;

/// The origin block hash in the BlockDAG.
pub const ORIGIN: Hash = Hash::from_bytes([0u8; 32]);

/// Sentinel hash representing None/unspecified block hash.
pub const NONE: Hash = Hash::from_bytes([0u8; 32]);

pub trait BlockHashExtensions {
    fn is_origin(&self) -> bool;
    fn is_none(&self) -> bool;
}

impl BlockHashExtensions for Hash {
    #[inline(always)]
    fn is_origin(&self) -> bool {
        *self == ORIGIN
    }

    #[inline(always)]
    fn is_none(&self) -> bool {
        *self == NONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_origin() {
        assert!(ORIGIN.is_origin());
        assert!(!Hash::from_bytes([1u8; 32]).is_origin());
    }
}
