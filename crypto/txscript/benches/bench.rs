use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use jio_hashes::{Hasher, TransactionSigningHash};
use jio_txscript::{
    ScriptBuilder, ScriptEngine, SigAlgorithm, standard::TX_SIG_CONTEXT, verify_pq_signature,
};
use k256::schnorr::signature::Signer as _;
use ml_dsa::{Keypair as _, MlDsa65, Seed, SigningKey as MlDsaSigningKey};

fn bench_txscript(c: &mut Criterion) {
    let sighash = TransactionSigningHash::hash(b"txscript-bench-sighash");

    let schnorr_sk = k256::schnorr::SigningKey::from_slice(&[0x11_u8; 32]).expect("secp key");
    let schnorr_vk = schnorr_sk.verifying_key();
    let schnorr_sig = schnorr_sk.sign(sighash.as_ref());

    let mldsa_sk = MlDsaSigningKey::<MlDsa65>::from_seed(&Seed::from([0x22_u8; 32]));
    let mldsa_vk = mldsa_sk.verifying_key();
    let mldsa_sig = mldsa_sk
        .expanded_key()
        .sign_deterministic(sighash.as_ref(), TX_SIG_CONTEXT)
        .expect("ml-dsa sign");

    let mut hybrid_pk = Vec::with_capacity(32 + 1_952);
    hybrid_pk.extend_from_slice(&schnorr_vk.to_bytes());
    hybrid_pk.extend_from_slice(&mldsa_vk.encode());

    let mut hybrid_sig = Vec::with_capacity(64 + 3_309);
    hybrid_sig.extend_from_slice(&schnorr_sig.to_bytes());
    hybrid_sig.extend_from_slice(&mldsa_sig.encode());

    c.bench_function("txscript/verify_schnorr", |b| {
        b.iter(|| {
            verify_pq_signature(
                SigAlgorithm::Secp256k1,
                black_box(&schnorr_vk.to_bytes()),
                black_box(&schnorr_sig.to_bytes()),
                black_box(&sighash),
            )
            .expect("verify")
        })
    });

    c.bench_function("txscript/verify_mldsa65", |b| {
        b.iter(|| {
            verify_pq_signature(
                SigAlgorithm::MlDsa65,
                black_box(&mldsa_vk.encode()),
                black_box(&mldsa_sig.encode()),
                black_box(&sighash),
            )
            .expect("verify")
        })
    });

    c.bench_function("txscript/verify_hybrid_schnorr_mldsa65", |b| {
        b.iter(|| {
            verify_pq_signature(
                SigAlgorithm::HybridSecpMlDsa65,
                black_box(&hybrid_pk),
                black_box(&hybrid_sig),
                black_box(&sighash),
            )
            .expect("verify")
        })
    });

    let mut sig_builder = ScriptBuilder::new();
    sig_builder.add_data(&schnorr_sig.to_bytes());
    let sig_script = sig_builder.drain();

    let mut pk_builder = ScriptBuilder::new();
    pk_builder.add_data(&schnorr_vk.to_bytes()).add_op(0xac);
    let pk_script = pk_builder.drain();

    c.bench_function("txscript/engine_execute_p2pk", |b| {
        b.iter(|| {
            let mut engine = ScriptEngine::new();
            engine
                .execute(
                    black_box(&sig_script),
                    black_box(&pk_script),
                    black_box(&sighash),
                )
                .expect("execute")
        })
    });
}

criterion_group!(benches, bench_txscript);
criterion_main!(benches);
