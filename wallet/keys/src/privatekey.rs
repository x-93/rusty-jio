//! Zeroized seed-backed private key supporting classical, ML-DSA-65, SLH-DSA-128s, and Hybrid signing.

use jio_hashes::{Hash, blake3};
use jio_txscript::standard::TX_SIG_CONTEXT;
use k256::schnorr::signature::Signer as _;
use ml_dsa::{Keypair as _, MlDsa65, Seed as MlDsaSeed, SigningKey as MlDsaSigningKey};
use slh_dsa::Shake128s;
use zeroize::Zeroizing;

use crate::error::WalletKeyError;
use crate::publickey::PublicKey;
use crate::result::Result;
use crate::secret::Secret;
use crate::types::KeyAlgorithm;

/// Seed-backed private key that expands full PQ signing keys lazily inside zeroized memory.
#[derive(Clone)]
pub struct PrivateKey {
    algorithm: KeyAlgorithm,
    seed: Secret,
}

impl PrivateKey {
    /// Creates a [`PrivateKey`] from an algorithm tag and a 32-byte zeroized [`Secret`] seed.
    pub const fn from_seed(algorithm: KeyAlgorithm, seed: Secret) -> Self {
        Self { algorithm, seed }
    }

    /// Returns the configured [`KeyAlgorithm`].
    pub const fn algorithm(&self) -> KeyAlgorithm {
        self.algorithm
    }

    /// Derives the corresponding [`PublicKey`].
    pub fn public_key(&self) -> Result<PublicKey> {
        let bytes = match self.algorithm {
            KeyAlgorithm::Secp256k1 => self
                .schnorr_signing_key()?
                .verifying_key()
                .to_bytes()
                .to_vec(),
            KeyAlgorithm::MlDsa65 => self.mldsa_signing_key().verifying_key().encode().to_vec(),
            KeyAlgorithm::SlhDsaShake128s => self.slhdsa_signing_key().verifying_key().to_vec(),
            KeyAlgorithm::HybridSecpMlDsa65 => {
                let secp_vk = self.schnorr_signing_key()?.verifying_key().to_bytes();
                let mldsa_vk = self.mldsa_signing_key().verifying_key().encode();
                let mut out = Vec::with_capacity(secp_vk.len() + mldsa_vk.len());
                out.extend_from_slice(&secp_vk);
                out.extend_from_slice(&mldsa_vk);
                out
            }
        };
        Ok(PublicKey::new(self.algorithm, bytes))
    }

    /// Signs a 32-byte transaction `sighash` deterministically under `TX_SIG_CONTEXT`.
    pub fn sign(&self, sighash: &Hash) -> Result<Vec<u8>> {
        match self.algorithm {
            KeyAlgorithm::Secp256k1 => {
                let sk = self.schnorr_signing_key()?;
                Ok(sk.sign(sighash.as_ref()).to_bytes().to_vec())
            }
            KeyAlgorithm::MlDsa65 => {
                let sk = self.mldsa_signing_key();
                let sig = sk
                    .expanded_key()
                    .sign_deterministic(sighash.as_ref(), TX_SIG_CONTEXT)
                    .map_err(|_| WalletKeyError::SigningFailed)?;
                Ok(sig.encode().to_vec())
            }
            KeyAlgorithm::SlhDsaShake128s => {
                let sk = self.slhdsa_signing_key();
                let sig = sk
                    .try_sign_with_context(sighash.as_ref(), TX_SIG_CONTEXT, None)
                    .map_err(|_| WalletKeyError::SigningFailed)?;
                Ok(sig.to_vec())
            }
            KeyAlgorithm::HybridSecpMlDsa65 => {
                let secp_sk = self.schnorr_signing_key()?;
                let secp_sig = secp_sk.sign(sighash.as_ref()).to_bytes();

                let mldsa_sk = self.mldsa_signing_key();
                let mldsa_sig = mldsa_sk
                    .expanded_key()
                    .sign_deterministic(sighash.as_ref(), TX_SIG_CONTEXT)
                    .map_err(|_| WalletKeyError::SigningFailed)?
                    .encode();

                let mut out = Vec::with_capacity(secp_sig.len() + mldsa_sig.len());
                out.extend_from_slice(&secp_sig);
                out.extend_from_slice(&mldsa_sig);
                Ok(out)
            }
        }
    }

    fn expand_subkey<const N: usize>(&self, label: &str) -> Zeroizing<[u8; N]> {
        let mut hasher = blake3::Hasher::new_derive_key(label);
        hasher.update(self.seed.as_bytes());
        let mut buf = Zeroizing::new([0_u8; N]);
        hasher.finalize_xof().fill(&mut buf[..]);
        buf
    }

    fn schnorr_signing_key(&self) -> Result<k256::schnorr::SigningKey> {
        // Rejection sampling across counter-domain-separated KDF outputs guarantees
        // valid non-zero Secp256k1 scalars < curve order.
        for counter in 0_u32..1_024 {
            let mut hasher = blake3::Hasher::new_derive_key("jio/wallet/secp256k1/v1");
            hasher.update(self.seed.as_bytes());
            hasher.update(&counter.to_le_bytes());
            let mut raw = Zeroizing::new([0_u8; 32]);
            hasher.finalize_xof().fill(&mut raw[..]);
            if let Ok(sk) = k256::schnorr::SigningKey::from_slice(&raw[..]) {
                return Ok(sk);
            }
        }
        Err(WalletKeyError::InvalidKeyBytes)
    }

    fn mldsa_signing_key(&self) -> MlDsaSigningKey<MlDsa65> {
        let raw = self.expand_subkey::<32>("jio/wallet/mldsa65/v1");
        MlDsaSigningKey::<MlDsa65>::from_seed(&MlDsaSeed::from(*raw))
    }

    fn slhdsa_signing_key(&self) -> slh_dsa::SigningKey<Shake128s> {
        let raw = self.expand_subkey::<48>("jio/wallet/slhdsa128s/v1");
        slh_dsa::SigningKey::<Shake128s>::slh_keygen_internal(
            &raw[..16],
            &raw[16..32],
            &raw[32..48],
        )
    }
}

impl std::fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrivateKey")
            .field("algorithm", &self.algorithm)
            .field("seed", &self.seed)
            .finish()
    }
}
