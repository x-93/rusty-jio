use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use jio_hashes::{BlockHash, Hasher, TransactionSigningHash, pow_hashers::PowHash};

fn bench_hashes(c: &mut Criterion) {
    let payload = [0x5a_u8; 256];
    c.bench_function("hashes/block_hash_256b", |b| {
        b.iter(|| BlockHash::hash(black_box(&payload)))
    });
    c.bench_function("hashes/tx_signing_hash_256b", |b| {
        b.iter(|| TransactionSigningHash::hash(black_box(&payload)))
    });
    c.bench_function("hashes/pow_hash_256b", |b| {
        b.iter(|| PowHash::hash(black_box(&payload)))
    });
}

criterion_group!(benches, bench_hashes);
criterion_main!(benches);
