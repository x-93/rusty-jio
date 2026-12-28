use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use jio_consensus::consensus::ConsensusEngine;
use jio_consensus::pipeline::body_processor::body_validation_in_isolation::validate_body_in_isolation;
use jio_consensus::processes::transaction_validator::transaction_validator_populated::validate_populated_transaction;
use jio_consensus_core::BlueWorkType;
use jio_consensus_core::block::Block;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
use jio_consensus_core::hashing;
use jio_consensus_core::hashing::sighash::{SigHashReusedValues, calc_signature_hash};
use jio_consensus_core::hashing::sighash_type::SigHashType;
use jio_consensus_core::header::Header;
use jio_consensus_core::network::{NetworkId, NetworkType};
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{
    PopulatedTransaction, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
    UtxoEntry,
};
use jio_core::service::Service;
use jio_database::db::MemoryStore;
use jio_hashes::Hash;
use jio_merkle::calc_merkle_root;
use jio_pow::State as PowState;
use k256::schnorr::signature::Signer as _;

fn bench_consensus_production(c: &mut Criterion) {
    // 1. Populated transaction validation (Schnorr P2PK) -> TPS
    let sk = k256::schnorr::SigningKey::from_slice(&[0x11_u8; 32]).expect("secp key");
    let vk = sk.verifying_key();
    let mut spk_bytes = Vec::with_capacity(34);
    spk_bytes.push(0x20);
    spk_bytes.extend_from_slice(&vk.to_bytes());
    spk_bytes.push(0xac);
    let spk = ScriptPublicKey::new(0, spk_bytes);

    let mut tx = Transaction::new(
        TX_VERSION,
        vec![TransactionInput::new(
            TransactionOutpoint::new(Hash::from_u64_word(1), 0),
            Vec::new(),
            0,
            1,
        )],
        vec![TransactionOutput::new(9_000, spk.clone())],
        0,
        SubnetworkId::NATIVE,
        0,
        Vec::new(),
    );
    let utxo = UtxoEntry::new(10_000, spk.clone(), 50, false);
    let unsigned = PopulatedTransaction::try_new(&tx, vec![utxo.clone()]).expect("pop");
    let mut reused = SigHashReusedValues::new();
    let sh = calc_signature_hash(&unsigned, 0, SigHashType::All, &mut reused).expect("sh");
    let sig = sk.sign(sh.as_ref());
    let mut ss = Vec::with_capacity(65);
    ss.push(SigHashType::All.to_u8());
    ss.extend_from_slice(&sig.to_bytes());
    tx.inputs[0].signature_script = ss;
    let signed_pop = PopulatedTransaction::try_new(&tx, vec![utxo]).expect("pop");

    let mut tx_group = c.benchmark_group("consensus_tx_validation");
    tx_group.throughput(Throughput::Elements(1));
    tx_group.bench_function("validate_populated_tx_schnorr", |b| {
        b.iter(|| validate_populated_transaction(black_box(&signed_pop), 200, 100).expect("valid"))
    });
    tx_group.finish();

    // 2. 100-tx block body validation in isolation -> TPS
    let coinbase = Transaction::new(
        TX_VERSION,
        Vec::new(),
        vec![TransactionOutput::new(33_500_000_000, spk.clone())],
        0,
        SubnetworkId::COINBASE,
        0,
        vec![0_u8; 21],
    );
    let mut txs = Vec::with_capacity(100);
    txs.push(coinbase);
    for i in 1..100_u64 {
        let t = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(i), 0),
                vec![0xaa_u8; 65],
                0,
                1,
            )],
            vec![TransactionOutput::new(9_000, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        txs.push(t);
    }
    let tx_hashes: Vec<Hash> = txs.iter().map(hashing::tx::hash).collect();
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
    let block = Block::new(header, txs);

    let mut body_group = c.benchmark_group("consensus_body_100tx");
    body_group.throughput(Throughput::Elements(100));
    body_group.bench_function("validate_body_in_isolation_100tx", |b| {
        b.iter(|| validate_body_in_isolation(black_box(&block)).expect("valid body"))
    });
    body_group.finish();

    // 3. Full ConsensusEngine setup + header/pow check benchmark
    let params = Params::from(NetworkId::new(NetworkType::Devnet));
    let genesis = params.genesis.hash;
    let store = MemoryStore::new();
    let mut engine = ConsensusEngine::new(params, store).expect("engine");
    engine.start().expect("start");
    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("scratchpad");
    let mut child_hdr = Header::new_finalized(
        BLOCK_VERSION,
        vec![vec![genesis]],
        Hash::ZERO,
        Hash::ZERO,
        Hash::ZERO,
        1_700_000_000_500,
        0x207f_ffff,
        0,
        1,
        engine.calc_block_work(0x207f_ffff),
        1,
        genesis,
    );
    let state = PowState::with_epoch(&child_hdr, scratchpad).expect("pow");
    child_hdr.nonce = (0..10_000).find(|&n| state.check_pow(n).0).expect("nonce");
    child_hdr.finalize();

    c.bench_function("consensus/validate_header_full", |b| {
        b.iter(|| {
            engine
                .validate_header(black_box(&child_hdr))
                .expect("valid header")
        })
    });
}

criterion_group!(benches, bench_consensus_production);
criterion_main!(benches);
