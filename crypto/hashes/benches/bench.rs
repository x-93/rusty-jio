use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use jio_hashes::{BlockHash, Hash, Hasher, TransactionSigningHash, pow_hashers::pow_hash};

fn bench_hashes(c: &mut Criterion) {
    let payload = [0x5a_u8; 256];
    let pre_pow = Hash::from_u64_word(7);
    c.bench_function("hashes/block_hash_256b", |b| {
        b.iter(|| BlockHash::hash(black_box(&payload)))
    });
    c.bench_function("hashes/tx_signing_hash_256b", |b| {
        b.iter(|| TransactionSigningHash::hash(black_box(&payload)))
    });
    c.bench_function("hashes/pow_hash_stage1", |b| {
        let mut nonce = 0_u64;
        b.iter(|| {
            nonce = nonce.wrapping_add(1);
            pow_hash(black_box(&pre_pow), 1_700_000_000_000, black_box(nonce))
        })
    });
}

criterion_group!(benches, bench_hashes);
criterion_main!(benches);
