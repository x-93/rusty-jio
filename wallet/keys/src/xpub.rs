//! Watch-only public key batch container for post-quantum wallets.

use jio_addresses::{Address, Prefix};

use crate::publickey::PublicKey;

/// Pre-derived batch of public keys for watch-only wallets.
///
/// Post-quantum schemes (`ML-DSA`, `SLH-DSA`) lack additive homomorphism, so watch-only
/// wallets consume pre-exported public key batches instead of deriving child keys from an `xpub`.
#[derive(Debug, Clone, Default)]
pub struct DerivedPubKeyBatch {
    keys: Vec<PublicKey>,
}

impl DerivedPubKeyBatch {
    /// Creates a batch from pre-derived public keys.
    pub fn new(keys: Vec<PublicKey>) -> Self {
        Self { keys }
    }

    /// Returns the stored public keys.
    pub fn keys(&self) -> &[PublicKey] {
        &self.keys
    }

    /// Converts all keys in this batch into compact 32-byte PQ addresses.
    pub fn addresses(&self, prefix: Prefix) -> Vec<Address> {
        self.keys.iter().map(|pk| pk.to_address(prefix)).collect()
    }
}
