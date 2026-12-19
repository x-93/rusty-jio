//! Hardened-only post-quantum HD key derivation using BLAKE3 KDF (`derive_key`).

use jio_hashes::blake3;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::derivation::traits::DerivePrivateKey;
use crate::derivation_path::{ChildNumber, DerivationPath, HARDENED_BIT};
use crate::error::WalletKeyError;
use crate::privatekey::PrivateKey;
use crate::result::Result;
use crate::secret::Secret;
use crate::types::KeyAlgorithm;

/// BLAKE3 `derive_key` context string for Gen2 PQ wallet derivation.
pub const PQ_DERIVE_CONTEXT: &str = "jio/wallet/pq/v1";

/// Extended hardened-only post-quantum key state (`seed + chain_code`).
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PqExtendedSeed {
    seed: [u8; 32],
    chain_code: [u8; 32],
    #[zeroize(skip)]
    algorithm: KeyAlgorithm,
}

impl PqExtendedSeed {
    /// Initializes a master [`PqExtendedSeed`] from arbitrary-length BIP-39 seed bytes.
    pub fn from_master_seed(master_seed: &[u8], algorithm: KeyAlgorithm) -> Self {
        let mut hasher = blake3::Hasher::new_derive_key("jio/wallet/pq/master/v1");
        hasher.update(master_seed);
        let mut out = Zeroizing::new([0_u8; 64]);
        hasher.finalize_xof().fill(&mut out[..]);

        let mut seed = [0_u8; 32];
        let mut chain_code = [0_u8; 32];
        seed.copy_from_slice(&out[..32]);
        chain_code.copy_from_slice(&out[32..]);
        Self {
            seed,
            chain_code,
            algorithm,
        }
    }

    /// Derives a hardened child [`PqExtendedSeed`], rejecting non-hardened indices.
    pub fn derive_child(&self, child: ChildNumber) -> Result<Self> {
        if !child.hardened {
            return Err(WalletKeyError::NonHardenedPQNotSupported(child.index));
        }
        let hardened_index = child.index | HARDENED_BIT;
        let mut hasher = blake3::Hasher::new_derive_key(PQ_DERIVE_CONTEXT);
        hasher.update(&self.seed);
        hasher.update(&self.chain_code);
        hasher.update(&hardened_index.to_be_bytes());
        let mut out = Zeroizing::new([0_u8; 64]);
        hasher.finalize_xof().fill(&mut out[..]);

        let mut seed = [0_u8; 32];
        let mut chain_code = [0_u8; 32];
        seed.copy_from_slice(&out[..32]);
        chain_code.copy_from_slice(&out[32..]);
        Ok(Self {
            seed,
            chain_code,
            algorithm: self.algorithm,
        })
    }

    /// Converts this extended seed into a leaf [`PrivateKey`].
    pub fn to_private_key(&self) -> PrivateKey {
        PrivateKey::from_seed(self.algorithm, Secret::new(self.seed))
    }
}

impl DerivePrivateKey for PqExtendedSeed {
    fn derive_path(&self, path: &DerivationPath) -> Result<PrivateKey> {
        path.ensure_all_hardened()?;
        let mut current = self.clone();
        for &child in path.children() {
            current = current.derive_child(child)?;
        }
        Ok(current.to_private_key())
    }
}
