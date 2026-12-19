//! Zeroized 32-byte seed container.

use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// 32-byte secret seed cleared from memory automatically on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Secret {
    bytes: [u8; 32],
}

impl Secret {
    /// Wraps a 32-byte secret seed.
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self { bytes }
    }

    /// Returns a borrowed slice of the secret seed bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }

    /// Copies the seed into a [`Zeroizing`] buffer.
    pub fn to_zeroizing(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.bytes)
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}
