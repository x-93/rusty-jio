//! Standard script templates and NIST post-quantum signature verification.

pub mod multisig;

use jio_addresses::{Address, Version};
use jio_hashes::Hash;
use k256::schnorr::signature::Verifier as _;
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};
use slh_dsa::Shake128s;

use crate::error::TxScriptError;
use crate::opcodes::macros::OP_CHECK_SIG_PQ;
use crate::result::Result;
use crate::script_builder::ScriptBuilder;

/// Domain-separation context string bound into FIPS 204/205 transaction signatures.
pub const TX_SIG_CONTEXT: &[u8] = b"jio-tx";

/// Schnorr x-only public key byte length.
pub const SECP256K1_PK_LEN: usize = 32;
/// Schnorr BIP-340 signature byte length.
pub const SECP256K1_SIG_LEN: usize = 64;
/// FIPS 204 ML-DSA-65 public key byte length.
pub const MLDSA65_PK_LEN: usize = 1_952;
/// FIPS 204 ML-DSA-65 signature byte length.
pub const MLDSA65_SIG_LEN: usize = 3_309;
/// FIPS 205 SLH-DSA-SHAKE-128s public key byte length.
pub const SLHDSA128S_PK_LEN: usize = 32;
/// FIPS 205 SLH-DSA-SHAKE-128s signature byte length.
pub const SLHDSA128S_SIG_LEN: usize = 7_856;

/// Supported classical, post-quantum, and hybrid signature algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SigAlgorithm {
    /// Classical BIP-340 Schnorr over Secp256k1.
    Secp256k1 = 0x01,
    /// NIST FIPS 204 ML-DSA-65.
    MlDsa65 = 0x02,
    /// NIST FIPS 205 SLH-DSA-SHAKE-128s.
    SlhDsaShake128s = 0x03,
    /// Fail-closed hybrid (Secp256k1 Schnorr + ML-DSA-65).
    HybridSecpMlDsa65 = 0x04,
}

impl TryFrom<u8> for SigAlgorithm {
    type Error = TxScriptError;

    fn try_from(value: u8) -> Result<Self> {
        match value {
            0x01 => Ok(Self::Secp256k1),
            0x02 => Ok(Self::MlDsa65),
            0x03 => Ok(Self::SlhDsaShake128s),
            0x04 => Ok(Self::HybridSecpMlDsa65),
            other => Err(TxScriptError::UnsupportedSignatureAlgorithm(other)),
        }
    }
}

/// Verifies a signature for `alg` over `sighash` against `pubkey`.
pub fn verify_pq_signature(
    alg: SigAlgorithm,
    pubkey: &[u8],
    signature: &[u8],
    sighash: &Hash,
) -> Result<()> {
    match alg {
        SigAlgorithm::Secp256k1 => verify_schnorr(pubkey, signature, sighash),
        SigAlgorithm::MlDsa65 => verify_mldsa65(pubkey, signature, sighash),
        SigAlgorithm::SlhDsaShake128s => verify_slhdsa128s(pubkey, signature, sighash),
        SigAlgorithm::HybridSecpMlDsa65 => {
            let expected_pk = SECP256K1_PK_LEN + MLDSA65_PK_LEN;
            if pubkey.len() != expected_pk {
                return Err(TxScriptError::InvalidPublicKeyLength {
                    expected: expected_pk,
                    actual: pubkey.len(),
                });
            }
            let expected_sig = SECP256K1_SIG_LEN + MLDSA65_SIG_LEN;
            if signature.len() != expected_sig {
                return Err(TxScriptError::InvalidSignatureLength {
                    expected: expected_sig,
                    actual: signature.len(),
                });
            }
            let (secp_pk, mldsa_pk) = pubkey.split_at(SECP256K1_PK_LEN);
            let (secp_sig, mldsa_sig) = signature.split_at(SECP256K1_SIG_LEN);
            // Fail closed: both classical and post-quantum checks must succeed.
            verify_schnorr(secp_pk, secp_sig, sighash)?;
            verify_mldsa65(mldsa_pk, mldsa_sig, sighash)
        }
    }
}

fn verify_schnorr(pubkey: &[u8], signature: &[u8], sighash: &Hash) -> Result<()> {
    if pubkey.len() != SECP256K1_PK_LEN {
        return Err(TxScriptError::InvalidPublicKeyLength {
            expected: SECP256K1_PK_LEN,
            actual: pubkey.len(),
        });
    }
    if signature.len() != SECP256K1_SIG_LEN {
        return Err(TxScriptError::InvalidSignatureLength {
            expected: SECP256K1_SIG_LEN,
            actual: signature.len(),
        });
    }
    let vk = k256::schnorr::VerifyingKey::from_slice(pubkey)
        .map_err(|_| TxScriptError::SignatureVerificationFailed)?;
    let sig = k256::schnorr::Signature::try_from(signature)
        .map_err(|_| TxScriptError::SignatureVerificationFailed)?;
    vk.verify(sighash.as_ref(), &sig)
        .map_err(|_| TxScriptError::SignatureVerificationFailed)
}

fn verify_mldsa65(pubkey: &[u8], signature: &[u8], sighash: &Hash) -> Result<()> {
    let enc_vk = EncodedVerifyingKey::<MlDsa65>::try_from(pubkey).map_err(|_| {
        TxScriptError::InvalidPublicKeyLength {
            expected: MLDSA65_PK_LEN,
            actual: pubkey.len(),
        }
    })?;
    let enc_sig = EncodedSignature::<MlDsa65>::try_from(signature).map_err(|_| {
        TxScriptError::InvalidSignatureLength {
            expected: MLDSA65_SIG_LEN,
            actual: signature.len(),
        }
    })?;
    let vk = VerifyingKey::<MlDsa65>::decode(&enc_vk);
    let sig =
        Signature::<MlDsa65>::decode(&enc_sig).ok_or(TxScriptError::SignatureVerificationFailed)?;
    if vk.verify_with_context(sighash.as_ref(), TX_SIG_CONTEXT, &sig) {
        Ok(())
    } else {
        Err(TxScriptError::SignatureVerificationFailed)
    }
}

fn verify_slhdsa128s(pubkey: &[u8], signature: &[u8], sighash: &Hash) -> Result<()> {
    if pubkey.len() != SLHDSA128S_PK_LEN {
        return Err(TxScriptError::InvalidPublicKeyLength {
            expected: SLHDSA128S_PK_LEN,
            actual: pubkey.len(),
        });
    }
    if signature.len() != SLHDSA128S_SIG_LEN {
        return Err(TxScriptError::InvalidSignatureLength {
            expected: SLHDSA128S_SIG_LEN,
            actual: signature.len(),
        });
    }
    let vk = slh_dsa::VerifyingKey::<Shake128s>::try_from(pubkey)
        .map_err(|_| TxScriptError::SignatureVerificationFailed)?;
    let sig = slh_dsa::Signature::<Shake128s>::try_from(signature)
        .map_err(|_| TxScriptError::SignatureVerificationFailed)?;
    vk.try_verify_with_context(sighash.as_ref(), TX_SIG_CONTEXT, &sig)
        .map_err(|_| TxScriptError::SignatureVerificationFailed)
}

/// Builds a pay-to-address script supporting compact 32-byte PQ hash-locked addresses.
pub fn pay_to_address_script(address: &Address) -> Vec<u8> {
    let mut builder = ScriptBuilder::new();
    match address.version {
        Version::PubKeyHashPQ => {
            builder.add_op(0xaa).add_data(&address.payload).add_op(0xab);
        }
        Version::PubKey | Version::ScriptHash => {
            builder.add_data(&address.payload).add_op(OP_CHECK_SIG_PQ);
        }
    }
    builder.drain()
}
