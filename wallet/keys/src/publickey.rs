//! Public key representation and compact 32-byte PQ address derivation.

use jio_addresses::{Address, Prefix};
use jio_txscript::SigAlgorithm;

use crate::types::KeyAlgorithm;

/// Algorithm-tagged verifying public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    algorithm: KeyAlgorithm,
    bytes: Vec<u8>,
}

impl PublicKey {
    /// Creates a [`PublicKey`] from an algorithm tag and raw encoded public key bytes.
    pub fn new(algorithm: KeyAlgorithm, bytes: Vec<u8>) -> Self {
        Self { algorithm, bytes }
    }

    /// Returns the [`KeyAlgorithm`].
    pub const fn algorithm(&self) -> KeyAlgorithm {
        self.algorithm
    }

    /// Returns the raw encoded public key bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Derives a compact 32-byte hash-locked [`Address`] (`PubKeyHashPQ`).
    pub fn to_address(&self, prefix: Prefix) -> Address {
        let alg: SigAlgorithm = self.algorithm.into();
        Address::from_pq_pubkey(prefix, alg as u8, &self.bytes)
    }
}
