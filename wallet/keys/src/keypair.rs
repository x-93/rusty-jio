//! Paired private/public key container.

use jio_hashes::Hash;
use jio_txscript::{SigAlgorithm, verify_pq_signature};

use crate::privatekey::PrivateKey;
use crate::publickey::PublicKey;
use crate::result::Result;
use crate::secret::Secret;
use crate::types::KeyAlgorithm;

/// Keypair pairing a seed-backed [`PrivateKey`] with its cached [`PublicKey`].
#[derive(Debug, Clone)]
pub struct Keypair {
    private_key: PrivateKey,
    public_key: PublicKey,
}

impl Keypair {
    /// Constructs a [`Keypair`] from a [`KeyAlgorithm`] and 32-byte zeroized [`Secret`] seed.
    pub fn from_seed(algorithm: KeyAlgorithm, seed: Secret) -> Result<Self> {
        let private_key = PrivateKey::from_seed(algorithm, seed);
        let public_key = private_key.public_key()?;
        Ok(Self {
            private_key,
            public_key,
        })
    }

    /// Returns the private key reference.
    pub const fn private_key(&self) -> &PrivateKey {
        &self.private_key
    }

    /// Returns the public key reference.
    pub const fn public_key(&self) -> &PublicKey {
        &self.public_key
    }

    /// Signs `sighash` using the underlying [`PrivateKey`].
    pub fn sign(&self, sighash: &Hash) -> Result<Vec<u8>> {
        self.private_key.sign(sighash)
    }

    /// Verifies `signature` over `sighash` using `jio-txscript`'s verifier.
    pub fn verify(&self, sighash: &Hash, signature: &[u8]) -> bool {
        let alg: SigAlgorithm = self.public_key.algorithm().into();
        verify_pq_signature(alg, self.public_key.as_bytes(), signature, sighash).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use jio_addresses::Prefix;
    use jio_hashes::{Hasher, TransactionSigningHash};

    use super::*;
    use crate::derivation::gen2_pq::hd::PqExtendedSeed;
    use crate::derivation::traits::DerivePrivateKey;
    use crate::derivation_path::DerivationPath;
    use crate::error::WalletKeyError;

    #[test]
    fn hardened_pq_derivation_and_hybrid_sign_verify() {
        let master = PqExtendedSeed::from_master_seed(
            b"quantum-safe-master-entropy",
            KeyAlgorithm::HybridSecpMlDsa65,
        );
        let hardened_path: DerivationPath = "m/44'/999'/0'/0'/0'".parse().expect("valid path");
        let sk = master
            .derive_path(&hardened_path)
            .expect("hardened derives");
        let pk = sk.public_key().expect("public key");

        let addr = pk.to_address(Prefix::Mainnet);
        assert_eq!(addr.payload.len(), 32);

        let sighash = TransactionSigningHash::hash(b"spend-utxo");
        let sig = sk.sign(&sighash).expect("hybrid sign");
        assert!(verify_pq_signature(pk.algorithm().into(), pk.as_bytes(), &sig, &sighash).is_ok());

        let non_hardened: DerivationPath = "m/44'/999'/0'/0/0".parse().expect("valid syntax");
        assert_eq!(
            master.derive_path(&non_hardened).unwrap_err(),
            WalletKeyError::NonHardenedPQNotSupported(0)
        );
    }

    #[test]
    fn mldsa65_and_slhdsa128s_roundtrip() {
        let sighash = TransactionSigningHash::hash(b"vault-spend");

        let mldsa = Keypair::from_seed(KeyAlgorithm::MlDsa65, Secret::new([0x33_u8; 32]))
            .expect("ml-dsa keypair");
        let mldsa_sig = mldsa.sign(&sighash).expect("ml-dsa sign");
        assert_eq!(mldsa.public_key().as_bytes().len(), 1_952);
        assert_eq!(mldsa_sig.len(), 3_309);
        assert!(mldsa.verify(&sighash, &mldsa_sig));

        // Run SLH-DSA signing in a thread with an explicit stack guard.
        let handle = std::thread::Builder::new()
            .stack_size(4 * 1024 * 1024)
            .spawn(move || {
                let slh =
                    Keypair::from_seed(KeyAlgorithm::SlhDsaShake128s, Secret::new([0x44_u8; 32]))
                        .expect("slh-dsa keypair");
                let sig = slh.sign(&sighash).expect("slh-dsa sign");
                assert_eq!(slh.public_key().as_bytes().len(), 32);
                assert_eq!(sig.len(), 7_856);
                assert!(slh.verify(&sighash, &sig));
            })
            .expect("spawn slh-dsa thread");
        handle.join().expect("slh-dsa test completes");
    }
}
