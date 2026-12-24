use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use jio_consensus_core::constants::TX_VERSION;
use jio_consensus_core::mass::calc_tx_compute_mass;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{Transaction, TransactionInput, TransactionOutpoint, TransactionOutput};
use jio_hashes::Hash;

fn sample_tx() -> Transaction {
    Transaction::new(
        TX_VERSION,
        vec![TransactionInput::new(
            TransactionOutpoint::new(Hash::from_u64_word(1), 0),
            vec![0xaa_u8; 65],
            0,
            1,
        )],
        vec![
            TransactionOutput::new(100_000, ScriptPublicKey::new(0, vec![0x20; 34])),
            TransactionOutput::new(900_000, ScriptPublicKey::new(0, vec![0x20; 34])),
        ],
        0,
        SubnetworkId::NATIVE,
        0,
        Vec::new(),
    )
}

fn bench_consensus_core(c: &mut Criterion) {
    let tx = sample_tx();
    let encoded = borsh::to_vec(&tx).expect("serialize");

    c.bench_function("consensus_core/borsh_serialize_tx", |b| {
        b.iter(|| borsh::to_vec(black_box(&tx)).expect("serialize"))
    });
    c.bench_function("consensus_core/borsh_deserialize_tx", |b| {
        b.iter(|| borsh::from_slice::<Transaction>(black_box(&encoded)).expect("deserialize"))
    });
    c.bench_function("consensus_core/calc_tx_compute_mass", |b| {
        b.iter(|| calc_tx_compute_mass(black_box(&tx)))
    });
}

criterion_group!(benches, bench_consensus_core);
criterion_main!(benches);
