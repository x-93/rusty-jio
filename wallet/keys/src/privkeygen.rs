//! Private key generator helpers.

use crate::derivation::gen2_pq::hd::PqExtendedSeed;
use crate::derivation::traits::DerivePrivateKey;
use crate::derivation_path::DerivationPath;
use crate::privatekey::PrivateKey;
use crate::result::Result;
use crate::types::KeyAlgorithm;

/// Deterministic private key generator rooted at a master seed.
#[derive(Clone)]
pub struct PrivateKeyGenerator {
    extended: PqExtendedSeed,
}

impl PrivateKeyGenerator {
    /// Initializes a generator from `master_seed` and `algorithm`.
    pub fn from_master_seed(master_seed: &[u8], algorithm: KeyAlgorithm) -> Self {
        Self {
            extended: PqExtendedSeed::from_master_seed(master_seed, algorithm),
        }
    }

    /// Derives a private key at `path` (must be hardened for PQ algorithms).
    pub fn derive(&self, path: &DerivationPath) -> Result<PrivateKey> {
        self.extended.derive_path(path)
    }
}
