//! Transaction script engine, builder, PQ signature verifiers, and script classifiers.

pub mod caches;
pub mod data_stack;
pub mod engine;
pub mod error;
pub mod opcodes {
    //! Opcode macros and definitions.
    pub mod macros;
}
pub mod result;
pub mod script_builder;
pub mod script_class;
pub mod standard;
pub mod wasm;

pub use engine::ScriptEngine;
pub use error::TxScriptError;
pub use result::Result;
pub use script_builder::ScriptBuilder;
pub use script_class::ScriptClass;
pub use standard::{SigAlgorithm, verify_pq_signature};

#[cfg(test)]
mod tests {
    use jio_hashes::{Hash, Hasher, TransactionSigningHash};
    use k256::schnorr::signature::Signer as _;
    use ml_dsa::{Keypair as _, MlDsa65, Seed, SigningKey as MlDsaSigningKey};

    use super::*;
    use crate::caches::SigCache;
    use crate::data_stack::{DataStack, MAX_PQ_ELEMENT_SIZE};

    #[test]
    fn hybrid_schnorr_and_mldsa65_sign_verify_and_fail_closed() {
        let msg_hash = TransactionSigningHash::hash(b"tx-sighash-demo");

        let schnorr_sk = k256::schnorr::SigningKey::from_slice(&[0x11_u8; 32]).expect("secp key");
        let schnorr_vk = schnorr_sk.verifying_key();
        let schnorr_sig = schnorr_sk.sign(msg_hash.as_ref());

        let mldsa_sk = MlDsaSigningKey::<MlDsa65>::from_seed(&Seed::from([0x22_u8; 32]));
        let mldsa_vk = mldsa_sk.verifying_key();
        let mldsa_sig = mldsa_sk
            .expanded_key()
            .sign_deterministic(msg_hash.as_ref(), standard::TX_SIG_CONTEXT)
            .expect("deterministic ml-dsa sign");

        let mut hybrid_pk = Vec::with_capacity(32 + 1_952);
        hybrid_pk.extend_from_slice(&schnorr_vk.to_bytes());
        hybrid_pk.extend_from_slice(&mldsa_vk.encode());

        let mut hybrid_sig = Vec::with_capacity(64 + 3_309);
        hybrid_sig.extend_from_slice(&schnorr_sig.to_bytes());
        hybrid_sig.extend_from_slice(&mldsa_sig.encode());

        verify_pq_signature(
            SigAlgorithm::HybridSecpMlDsa65,
            &hybrid_pk,
            &hybrid_sig,
            &msg_hash,
        )
        .expect("valid hybrid signature verifies");

        // Corrupting the classical leg must fail closed even when ML-DSA is valid.
        let mut bad_classical = hybrid_sig.clone();
        bad_classical[0] ^= 0xff;
        assert_eq!(
            verify_pq_signature(
                SigAlgorithm::HybridSecpMlDsa65,
                &hybrid_pk,
                &bad_classical,
                &msg_hash,
            ),
            Err(TxScriptError::SignatureVerificationFailed)
        );

        // Corrupting the PQ leg must fail closed even when Schnorr is valid.
        let mut bad_pq = hybrid_sig;
        bad_pq[100] ^= 0xff;
        assert_eq!(
            verify_pq_signature(
                SigAlgorithm::HybridSecpMlDsa65,
                &hybrid_pk,
                &bad_pq,
                &msg_hash,
            ),
            Err(TxScriptError::SignatureVerificationFailed)
        );
    }

    #[test]
    fn stack_allows_pq_elements_and_sig_cache_keys_by_hash() {
        let mut stack = DataStack::default();
        stack.push(vec![0_u8; 3_309]).expect("ML-DSA sig fits");
        assert_eq!(
            stack.push(vec![0_u8; MAX_PQ_ELEMENT_SIZE + 1]),
            Err(TxScriptError::ElementTooLarge(MAX_PQ_ELEMENT_SIZE + 1))
        );

        let cache = SigCache::new(2);
        let k1 = SigCache::compute_key(&Hash::ZERO, 0, &Hash::from(1), &Hash::from(2));
        let k2 = SigCache::compute_key(&Hash::ZERO, 1, &Hash::from(1), &Hash::from(2));
        let k3 = SigCache::compute_key(&Hash::ZERO, 2, &Hash::from(1), &Hash::from(2));
        cache.insert(k1);
        cache.insert(k2);
        assert!(cache.contains(&k1));
        cache.insert(k3);
        assert!(!cache.contains(&k1));
        assert!(cache.contains(&k3));
    }
}
