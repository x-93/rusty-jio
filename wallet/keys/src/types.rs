//! Supported classical, post-quantum, and hybrid key algorithms.

use jio_txscript::SigAlgorithm;

/// Key generation and signing algorithm selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyAlgorithm {
    /// Classical BIP-340 Schnorr over Secp256k1.
    Secp256k1,
    /// NIST FIPS 204 ML-DSA-65.
    MlDsa65,
    /// NIST FIPS 205 SLH-DSA-SHAKE-128s.
    SlhDsaShake128s,
    /// Fail-closed Hybrid (Secp256k1 Schnorr + ML-DSA-65).
    HybridSecpMlDsa65,
}

impl From<KeyAlgorithm> for SigAlgorithm {
    fn from(value: KeyAlgorithm) -> Self {
        match value {
            KeyAlgorithm::Secp256k1 => Self::Secp256k1,
            KeyAlgorithm::MlDsa65 => Self::MlDsa65,
            KeyAlgorithm::SlhDsaShake128s => Self::SlhDsaShake128s,
            KeyAlgorithm::HybridSecpMlDsa65 => Self::HybridSecpMlDsa65,
        }
    }
}
