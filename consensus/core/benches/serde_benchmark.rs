use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use jio_consensus_core::BlueWorkType;
use jio_consensus_core::block::Block;
use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
use jio_consensus_core::header::Header;
use jio_consensus_core::mass::calc_tx_compute_mass;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{
    Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
};
use jio_hashes::Hash;
use jio_merkle::calc_merkle_root;

fn sample_tx(seed: u64) -> Transaction {
    Transaction::new(
        TX_VERSION,
        vec![TransactionInput::new(
            TransactionOutpoint::new(Hash::from_u64_word(seed), 0),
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

fn sample_block(tx_count: usize) -> Block {
    let txs: Vec<Transaction> = (1..=tx_count as u64).map(sample_tx).collect();
    let tx_hashes: Vec<Hash> = txs
        .iter()
        .map(jio_consensus_core::hashing::tx::hash)
        .collect();
    let merkle = calc_merkle_root(&tx_hashes);
    let header = Header::new_finalized(
        BLOCK_VERSION,
        vec![vec![Hash::from_u64_word(1)]],
        merkle,
        merkle,
        Hash::ZERO,
        1_700_000_000_000,
        0x207f_ffff,
        0,
        1,
        BlueWorkType::from_u64(1),
        1,
        Hash::ZERO,
    );
    Block::new(header, txs)
}

fn bench_consensus_core(c: &mut Criterion) {
    let tx = sample_tx(1);
    let encoded_tx = borsh::to_vec(&tx).expect("serialize tx");

    let mut tx_group = c.benchmark_group("consensus_core_tx");
    tx_group.throughput(Throughput::Bytes(encoded_tx.len() as u64));
    tx_group.bench_function("borsh_serialize_tx", |b| {
        b.iter(|| borsh::to_vec(black_box(&tx)).expect("serialize"))
    });
    tx_group.bench_function("borsh_deserialize_tx", |b| {
        b.iter(|| borsh::from_slice::<Transaction>(black_box(&encoded_tx)).expect("deserialize"))
    });
    tx_group.finish();

    c.bench_function("consensus_core/calc_tx_compute_mass", |b| {
        b.iter(|| calc_tx_compute_mass(black_box(&tx)))
    });

    let block = sample_block(100);
    let encoded_block = borsh::to_vec(&block).expect("serialize block");
    let mut blk_group = c.benchmark_group("consensus_core_block_100tx");
    blk_group.throughput(Throughput::Bytes(encoded_block.len() as u64));
    blk_group.bench_function("borsh_serialize_block_100tx", |b| {
        b.iter(|| borsh::to_vec(black_box(&block)).expect("serialize"))
    });
    blk_group.bench_function("borsh_deserialize_block_100tx", |b| {
        b.iter(|| borsh::from_slice::<Block>(black_box(&encoded_block)).expect("deserialize"))
    });
    blk_group.finish();

    let mut merkle_group = c.benchmark_group("consensus_core_merkle_100tx");
    merkle_group.throughput(Throughput::Elements(100));
    merkle_group.bench_function("verify_merkle_root_100tx", |b| {
        b.iter(|| black_box(&block).verify_merkle_root())
    });
    merkle_group.finish();
}

criterion_group!(benches, bench_consensus_core);
criterion_main!(benches);
