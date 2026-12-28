use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use jio_consensus_core::BlueWorkType;
use jio_consensus_core::coinbase::MinerData;
use jio_consensus_core::constants::TX_VERSION;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{
    Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
};
use jio_hashes::Hash;
use jio_mining::block_template::{BlockTemplateRequest, build_block_template};
use jio_mining::mempool::Mempool;

fn make_tx(i: u64) -> Transaction {
    Transaction::new(
        TX_VERSION,
        vec![TransactionInput::new(
            TransactionOutpoint::new(Hash::from_u64_word(i + 1), 0),
            vec![0xaa_u8; 65],
            0,
            1,
        )],
        vec![TransactionOutput::new(
            10_000,
            ScriptPublicKey::new(0, vec![0x20; 34]),
        )],
        0,
        SubnetworkId::NATIVE,
        0,
        Vec::new(),
    )
}

fn bench_mining(c: &mut Criterion) {
    let txs: Vec<Transaction> = (0..1_000_u64).map(make_tx).collect();

    let mut insert_group = c.benchmark_group("mining_mempool");
    insert_group.throughput(Throughput::Elements(1_000));
    insert_group.bench_function("insert_1000_txs", |b| {
        b.iter(|| {
            let mut mp = Mempool::new(500_000, 1);
            for (i, tx) in txs.iter().enumerate() {
                mp.insert(tx.clone(), 400, 1_000 + (i as u64))
                    .expect("insert");
            }
            black_box(mp.len())
        })
    });
    insert_group.finish();

    let mut populated_mp = Mempool::new(500_000, 1);
    for (i, tx) in txs.iter().enumerate() {
        populated_mp
            .insert(tx.clone(), 400, 1_000 + (i as u64))
            .expect("insert");
    }
    let req = BlockTemplateRequest {
        parents: vec![Hash::from_u64_word(1)],
        timestamp_ms: 1_700_000_000_000,
        bits: 0x207f_ffff,
        daa_score: 1,
        blue_work: BlueWorkType::from_u64(1),
        blue_score: 1,
        pruning_point: Hash::ZERO,
        utxo_commitment: Hash::ZERO,
        base_subsidy: 33_500_000_000,
        coinbase_data: MinerData::new(ScriptPublicKey::new(0, vec![0x20; 34]), Vec::new()),
        max_block_mass: 500_000,
    };

    let mut tmpl_group = c.benchmark_group("mining_template");
    tmpl_group.throughput(Throughput::Elements(1_000));
    tmpl_group.bench_function("build_block_template_1000_txs", |b| {
        b.iter(|| build_block_template(black_box(&populated_mp), black_box(&req)).expect("tmpl"))
    });
    tmpl_group.finish();
}

criterion_group!(benches, bench_mining);
criterion_main!(benches);
