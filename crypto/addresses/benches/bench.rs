use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use jio_addresses::{Address, Prefix};

fn bench_addresses(c: &mut Criterion) {
    let pk = [0xab_u8; 1_952];
    let addr = Address::from_pq_pubkey(Prefix::Testnet, 0x04, &pk);
    let encoded = addr.encode();

    c.bench_function("addresses/from_pq_pubkey_1952b", |b| {
        b.iter(|| Address::from_pq_pubkey(Prefix::Testnet, 0x04, black_box(&pk)))
    });
    c.bench_function("addresses/bech32m_encode", |b| {
        b.iter(|| black_box(&addr).encode())
    });
    c.bench_function("addresses/bech32m_decode", |b| {
        b.iter(|| Address::decode(black_box(&encoded)).expect("valid address"))
    });
}

criterion_group!(benches, bench_addresses);
criterion_main!(benches);
