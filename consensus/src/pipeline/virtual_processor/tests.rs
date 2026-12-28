//! Virtual processor unit tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use jio_consensus_core::{
    BlockHashMap, BlueWorkType, HashMapCustomHasher,
    api::ConsensusApi,
    block::Block,
    config::params::MAINNET_PARAMS,
    constants::{BLOCK_VERSION, SOMPI_PER_JIO, TX_VERSION},
    hashing::{
        self,
        sighash::{SigHashReusedValues, calc_signature_hash},
        sighash_type::SigHashType,
    },
    header::Header,
    merkle::calc_merkle_root,
    subnets::SubnetworkId,
    tx::{
        PopulatedTransaction, ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint,
        TransactionOutput, UtxoEntry,
    },
    utxo::utxo_view::UtxoView,
};
use jio_database::MemoryStore;
use jio_database::db::{DbEntries, KeyValueStore, WriteBatch};
use jio_database::errors::DbError;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, State as PowState};
use jio_quhash::QuHash384;
use k256::schnorr::signature::Signer as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::consensus::ConsensusEngine;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::GhostdagData;
use crate::processes::difficulty::calc_work;

use super::errors::VirtualProcessorError;
use super::test_block_builder::build_test_block;
use super::{
    VirtualParentCandidate, VirtualProcessor, VirtualQuHashState, apply_utxo_diff_to_quhash384,
    compute_selected_chain_diff, encode_utxo_for_quhash384, pick_virtual_parents_ordered,
    quhash384_commit32,
};

const TEST_BITS: u32 = 0x207f_ffff;

fn test_signer() -> (k256::schnorr::SigningKey, ScriptPublicKey) {
    let sk = k256::schnorr::SigningKey::from_slice(&[0x33_u8; 32]).expect("secp key");
    let vk = sk.verifying_key();
    let mut spk_bytes = Vec::with_capacity(34);
    spk_bytes.push(0x20);
    spk_bytes.extend_from_slice(&vk.to_bytes());
    spk_bytes.push(0xac);
    (sk, ScriptPublicKey::new(0, spk_bytes))
}

fn make_coinbase(blue_score: u64, subsidy: u64, spk: ScriptPublicKey, extra: &[u8]) -> Transaction {
    let mut payload = Vec::with_capacity(19 + extra.len());
    payload.extend_from_slice(&blue_score.to_le_bytes());
    payload.extend_from_slice(&subsidy.to_le_bytes());
    payload.extend_from_slice(&0_u16.to_le_bytes());
    payload.push(0_u8);
    payload.extend_from_slice(extra);
    Transaction::new(
        TX_VERSION,
        Vec::new(),
        vec![TransactionOutput::new(subsidy, spk)],
        0,
        SubnetworkId::COINBASE,
        0,
        payload,
    )
}

fn sign_spend(
    sk: &k256::schnorr::SigningKey,
    prev_outpoint: TransactionOutpoint,
    prev_entry: UtxoEntry,
    output_value: u64,
    spk: ScriptPublicKey,
    lock_time: u64,
) -> Transaction {
    let mut tx = Transaction::new(
        TX_VERSION,
        vec![TransactionInput::new(prev_outpoint, Vec::new(), 0, 1)],
        vec![TransactionOutput::new(output_value, spk)],
        lock_time,
        SubnetworkId::NATIVE,
        0,
        Vec::new(),
    );
    let pop = PopulatedTransaction::try_new(&tx, vec![prev_entry]).expect("populate tx");
    let mut reused = SigHashReusedValues::new();
    let sh = calc_signature_hash(&pop, 0, SigHashType::All, &mut reused).expect("sighash");
    let sig = sk.sign(sh.as_ref());
    let mut sig_script = Vec::with_capacity(65);
    sig_script.push(SigHashType::All.to_u8());
    sig_script.extend_from_slice(&sig.to_bytes());
    tx.inputs[0].signature_script = sig_script;
    tx
}

fn mine_block(
    scratchpad: Arc<EpochScratchpad>,
    parent: &Header,
    timestamp: u64,
    daa_score: u64,
    txs: Vec<Transaction>,
) -> Block {
    let tx_hashes: Vec<Hash> = txs.iter().map(hashing::tx::hash).collect();
    let merkle_root = calc_merkle_root(&tx_hashes);
    let blue_score = parent.blue_score + 1;
    let blue_work = parent.blue_work + calc_work(parent.bits);
    let mut header = Header::new_finalized(
        BLOCK_VERSION,
        vec![vec![parent.hash]],
        merkle_root,
        Hash::ZERO,
        Hash::ZERO,
        timestamp,
        TEST_BITS,
        0,
        daa_score,
        blue_work,
        blue_score,
        Hash::ZERO,
    );
    let state = PowState::with_epoch(&header, scratchpad).expect("pow state");
    header.nonce = (0_u64..100_000)
        .find(|&n| state.check_pow(n).0)
        .expect("easy target mines nonce");
    header.finalize();
    Block::new(header, txs)
}

fn genesis_header(params: &jio_consensus_core::config::params::Params) -> Header {
    Header {
        hash: params.genesis.hash,
        bits: params.genesis.bits,
        blue_score: 0,
        blue_work: BlueWorkType::ZERO,
        ..Header::from(&params.genesis)
    }
}

fn verified_quhash384_commitment<S: KeyValueStore>(engine: &ConsensusEngine<S>) -> Hash {
    let (digest, opening, entries) = engine.export_quhash384_snapshot().expect("snapshot");
    let max_events = entries.len().saturating_mul(2);
    assert!(
        ConsensusEngine::<S>::verify_quhash384_snapshot(&digest, opening, &entries, max_events),
        "QuHash384 snapshot opening failed verification"
    );
    assert_eq!(
        entries.into_iter().collect::<BTreeMap<_, _>>(),
        utxo_map(engine)
    );
    quhash384_commit32(&digest)
}

fn utxo_map<S: KeyValueStore>(
    engine: &ConsensusEngine<S>,
) -> BTreeMap<TransactionOutpoint, UtxoEntry> {
    engine
        .utxo_set()
        .entries()
        .expect("entries")
        .into_iter()
        .collect()
}

struct ScanCountingStore {
    inner: MemoryStore,
    scans: Arc<AtomicUsize>,
}

impl ScanCountingStore {
    fn new(scans: Arc<AtomicUsize>) -> Self {
        Self {
            inner: MemoryStore::new(),
            scans,
        }
    }
}

impl KeyValueStore for ScanCountingStore {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
        self.inner.get(key)
    }

    fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
        self.inner.put(key, value)
    }

    fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        self.inner.delete(key)
    }

    fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
        self.inner.contains(key)
    }

    fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        self.inner.write_batch(batch)
    }

    fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
        self.scans.fetch_add(1, Ordering::Relaxed);
        self.inner.prefix_scan(prefix)
    }
}

#[test]
fn builds_block_with_expected_parents() {
    let block = build_test_block(vec![Hash::ZERO], 7);
    assert_eq!(block.header.nonce, 7);
}

#[test]
fn pick_virtual_parents_is_bounded_filtered_and_order_independent() {
    let h1 = Hash::from_u64_word(1);
    let h2 = Hash::from_u64_word(2);
    let h3 = Hash::from_u64_word(3);
    let h4 = Hash::from_u64_word(4);
    let h5 = Hash::from_u64_word(5);
    let h_bad = Hash::from_u64_word(99);

    let cands_a = vec![
        VirtualParentCandidate {
            hash: h_bad,
            blue_work: 1000.into(),
            mergeset_size: 1,
            is_pruned_or_invalid: true,
        },
        VirtualParentCandidate {
            hash: h1,
            blue_work: 50.into(),
            mergeset_size: 2,
            is_pruned_or_invalid: false,
        },
        VirtualParentCandidate {
            hash: h2,
            blue_work: 100.into(),
            mergeset_size: 2,
            is_pruned_or_invalid: false,
        },
        VirtualParentCandidate {
            hash: h3,
            blue_work: 100.into(),
            mergeset_size: 2,
            is_pruned_or_invalid: false,
        },
        // Duplicate of h3 must be ignored.
        VirtualParentCandidate {
            hash: h3,
            blue_work: 100.into(),
            mergeset_size: 2,
            is_pruned_or_invalid: false,
        },
        VirtualParentCandidate {
            hash: h4,
            blue_work: 80.into(),
            mergeset_size: 10, // Exceeds mergeset_size_limit = 5; skipped.
            is_pruned_or_invalid: false,
        },
        VirtualParentCandidate {
            hash: h5,
            blue_work: 70.into(),
            mergeset_size: 2,
            is_pruned_or_invalid: false,
        },
    ];
    let mut cands_b = cands_a.clone();
    cands_b.reverse();

    // Limit max_block_parents = 3, mergeset_size_limit = 5.
    // Tie between h3 and h2 at blue_work=100 breaks descending by hash -> h3 then h2.
    // h4 is skipped because mergeset_size 2+10 > 5. h5 fits (2+2 <= 5).
    let picked_a = pick_virtual_parents_ordered(&cands_a, 3, 5);
    let picked_b = pick_virtual_parents_ordered(&cands_b, 3, 5);
    assert_eq!(picked_a, picked_b);
    assert_eq!(picked_a, vec![h3, h2, h5]);
    assert!(!picked_a.contains(&h_bad));
    assert!(!picked_a.contains(&h4));

    assert!(pick_virtual_parents_ordered(&cands_a, 0, 5).is_empty());
}

#[test]
fn side_chain_block_does_not_mutate_utxo_set_or_quhash() {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    // Cap virtual parents to 1 so a lighter parallel side-chain tip stays outside virtual mergeset.
    params.max_block_parents = 1;
    let scans = Arc::new(AtomicUsize::new(0));
    let engine = ConsensusEngine::new(params.clone(), ScanCountingStore::new(Arc::clone(&scans)))
        .expect("engine");
    let scratchpad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
    let (_sk, spk) = test_signer();
    let genesis_hdr = genesis_header(&params);
    let genesis = genesis_hdr.hash;
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = engine.calc_block_subsidy(0);

    // Canonical tip A (heavier hash tie-break or higher work via child A2).
    let cb_a = make_coinbase(1, subsidy, spk.clone(), b"block-a");
    let a = mine_block(
        Arc::clone(&scratchpad),
        &genesis_hdr,
        base_ts,
        genesis_hdr.daa_score + 1,
        vec![cb_a],
    );
    scans.store(0, Ordering::Relaxed);
    let _a_hash = engine.submit_block(&a).expect("submit a");
    assert_eq!(
        scans.load(Ordering::Relaxed),
        0,
        "no prefix_scan during submit_block(a)"
    );

    let cb_a2 = make_coinbase(2, subsidy, spk.clone(), b"block-a2");
    let a2 = mine_block(
        Arc::clone(&scratchpad),
        &a.header,
        base_ts + 1_000,
        a.header.daa_score + 1,
        vec![cb_a2],
    );
    scans.store(0, Ordering::Relaxed);
    let a2_hash = engine.submit_block(&a2).expect("submit a2");
    assert_eq!(
        scans.load(Ordering::Relaxed),
        0,
        "no prefix_scan during submit_block(a2)"
    );

    let utxos_before = utxo_map(&engine);
    let vs_before = engine.get_virtual_state().expect("vs").expect("present");
    let sink_before = engine.get_sink().expect("sink");
    assert_eq!(sink_before, a2_hash);

    // Shorter side-chain block S branching from genesis.
    let cb_s = make_coinbase(1, subsidy, spk, b"side-s");
    let side_op = TransactionOutpoint::new(cb_s.id(), 0);
    let s = mine_block(
        scratchpad,
        &genesis_hdr,
        base_ts + 2_000,
        genesis_hdr.daa_score + 1,
        vec![cb_s],
    );
    scans.store(0, Ordering::Relaxed);
    let _s_hash = engine.submit_block(&s).expect("submit side s");
    assert_eq!(
        scans.load(Ordering::Relaxed),
        0,
        "no prefix_scan during side-chain submit_block"
    );
    let _ = genesis;

    assert_eq!(utxo_map(&engine), utxos_before);
    assert!(!engine.utxo_set().has_utxo(&side_op));
    let vs_after = engine.get_virtual_state().expect("vs").expect("present");
    assert_eq!(vs_after.utxo_commitment, vs_before.utxo_commitment);
    assert_eq!(
        verified_quhash384_commitment(&engine),
        vs_before.utxo_commitment
    );
    assert_eq!(engine.get_sink().expect("sink"), a2_hash);
}

#[test]
fn parallel_double_spend_resolves_deterministically_regardless_of_arrival_order() {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    params.coinbase_maturity = 1;
    let (sk, spk) = test_signer();
    let genesis_hdr = genesis_header(&params);
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = 33_500_000_000_u64;

    // Build shared seed block maturing a spendable coinbase UTXO.
    let seed_engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("seed");
    let scratchpad = seed_engine
        .epoch_scratchpad(seed_engine.epoch_seed())
        .expect("pad");
    let cb_seed = make_coinbase(1, subsidy, spk.clone(), b"seed");
    let seed_op = TransactionOutpoint::new(cb_seed.id(), 0);
    let seed_daa = genesis_hdr.daa_score + 1;
    let seed_entry = UtxoEntry::new(subsidy, spk.clone(), seed_daa, true);
    let seed_block = mine_block(
        Arc::clone(&scratchpad),
        &genesis_hdr,
        base_ts,
        seed_daa,
        vec![cb_seed],
    );

    // Two conflicting parallel blocks both spending `seed_op` at daa_score = seed_daa + 1.
    let branch_daa = seed_daa + 1;
    let spend_a = sign_spend(
        &sk,
        seed_op,
        seed_entry.clone(),
        subsidy - SOMPI_PER_JIO,
        spk.clone(),
        0,
    );
    let out_a = TransactionOutpoint::new(spend_a.id(), 0);
    let block_a = mine_block(
        Arc::clone(&scratchpad),
        &seed_block.header,
        base_ts + 1_000,
        branch_daa,
        vec![
            make_coinbase(2, subsidy + SOMPI_PER_JIO, spk.clone(), b"branch-a"),
            spend_a,
        ],
    );

    let spend_b = sign_spend(
        &sk,
        seed_op,
        seed_entry,
        subsidy - 2 * SOMPI_PER_JIO,
        spk.clone(),
        1,
    );
    let out_b = TransactionOutpoint::new(spend_b.id(), 0);
    let block_b = mine_block(
        scratchpad,
        &seed_block.header,
        base_ts + 1_000,
        branch_daa,
        vec![
            make_coinbase(2, subsidy + 2 * SOMPI_PER_JIO, spk, b"branch-b"),
            spend_b,
        ],
    );

    let e1 = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("e1");
    e1.submit_block(&seed_block).expect("seed e1");
    e1.submit_block(&block_a).expect("a e1");
    e1.submit_block(&block_b).expect("b e1");

    let e2 = ConsensusEngine::new(params, MemoryStore::new()).expect("e2");
    e2.submit_block(&seed_block).expect("seed e2");
    e2.submit_block(&block_b).expect("b e2");
    e2.submit_block(&block_a).expect("a e2");

    // Both arrival orders must converge to the exact same canonical winner, UTXO set, and QuHash384.
    assert_eq!(e1.get_sink().expect("sink1"), e2.get_sink().expect("sink2"));
    assert_eq!(utxo_map(&e1), utxo_map(&e2));
    let vs1 = e1.get_virtual_state().expect("vs1").expect("present");
    let vs2 = e2.get_virtual_state().expect("vs2").expect("present");
    assert_eq!(vs1.utxo_commitment, vs2.utxo_commitment);
    assert_eq!(vs1.utxo_commitment, verified_quhash384_commitment(&e1));
    let (d1, o1, _) = e1.export_quhash384_snapshot().expect("snap1");
    let (d2, o2, _) = e2.export_quhash384_snapshot().expect("snap2");
    assert_eq!(d1, d2);
    assert_eq!(o1, o2);

    let a_live = e1.utxo_set().has_utxo(&out_a);
    let b_live = e1.utxo_set().has_utxo(&out_b);
    assert_ne!(
        a_live, b_live,
        "exactly one double-spend output must be live"
    );
    assert!(!e1.utxo_set().has_utxo(&seed_op));
}

#[test]
fn reorg_rolls_back_old_branch_and_applies_heavier_branch_with_matching_quhash() {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    params.coinbase_maturity = 1;
    // Ensure branch A is not kept in virtual's mergeset after S2 triggers a reorg, verifying pure rollback.
    params.max_block_parents = 1;
    let (sk, spk) = test_signer();
    let scans = Arc::new(AtomicUsize::new(0));
    let engine = ConsensusEngine::new(params.clone(), ScanCountingStore::new(Arc::clone(&scans)))
        .expect("engine");
    let scratchpad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
    let genesis_hdr = genesis_header(&params);
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = engine.calc_block_subsidy(0);

    // Seed block creating spendable coinbase UTXO.
    let cb_seed = make_coinbase(1, subsidy, spk.clone(), b"seed");
    let seed_op = TransactionOutpoint::new(cb_seed.id(), 0);
    let seed_daa = genesis_hdr.daa_score + 1;
    let seed_entry = UtxoEntry::new(subsidy, spk.clone(), seed_daa, true);
    let seed_block = mine_block(
        Arc::clone(&scratchpad),
        &genesis_hdr,
        base_ts,
        seed_daa,
        vec![cb_seed],
    );
    let seed_hash = engine.submit_block(&seed_block).expect("seed");
    assert_eq!(engine.get_sink().expect("sink"), seed_hash);

    // Branch A (1 block above seed): spends seed_op -> out_a.
    let branch_daa = seed_daa + 1;
    let spend_a = sign_spend(
        &sk,
        seed_op,
        seed_entry.clone(),
        subsidy - SOMPI_PER_JIO,
        spk.clone(),
        0,
    );
    let out_a = TransactionOutpoint::new(spend_a.id(), 0);
    let cb_a = make_coinbase(2, subsidy + SOMPI_PER_JIO, spk.clone(), b"branch-a");
    let cb_a_op = TransactionOutpoint::new(cb_a.id(), 0);
    let block_a = mine_block(
        Arc::clone(&scratchpad),
        &seed_block.header,
        base_ts + 1_000,
        branch_daa,
        vec![cb_a, spend_a],
    );
    let hash_a = engine.submit_block(&block_a).expect("submit a");
    assert_eq!(engine.get_sink().expect("sink"), hash_a);
    assert!(engine.utxo_set().has_utxo(&out_a));
    assert!(engine.utxo_set().has_utxo(&cb_a_op));

    // Branch S -> S2 (2 blocks above seed): spends seed_op -> out_s -> out_s2.
    let spend_s = sign_spend(
        &sk,
        seed_op,
        seed_entry,
        subsidy - SOMPI_PER_JIO,
        spk.clone(),
        1,
    );
    let out_s = TransactionOutpoint::new(spend_s.id(), 0);
    let out_s_entry = UtxoEntry::new(subsidy - SOMPI_PER_JIO, spk.clone(), branch_daa, false);
    let block_s = mine_block(
        Arc::clone(&scratchpad),
        &seed_block.header,
        base_ts + 2_000,
        branch_daa,
        vec![
            make_coinbase(2, subsidy + SOMPI_PER_JIO, spk.clone(), b"branch-s"),
            spend_s,
        ],
    );
    let hash_s = engine.submit_block(&block_s).expect("submit s");
    // Before S2 arrives, if S loses tie-break to A, A stays sink; once S2 arrives, S2 MUST win!
    let sink_after_s = engine.get_sink().expect("sink after s");
    assert!(sink_after_s == hash_a || sink_after_s == hash_s);

    let spend_s2 = sign_spend(
        &sk,
        out_s,
        out_s_entry,
        subsidy - 2 * SOMPI_PER_JIO,
        spk.clone(),
        2,
    );
    let out_s2 = TransactionOutpoint::new(spend_s2.id(), 0);
    let block_s2 = mine_block(
        scratchpad,
        &block_s.header,
        base_ts + 3_000,
        branch_daa + 1,
        vec![
            make_coinbase(3, subsidy + SOMPI_PER_JIO, spk, b"branch-s2"),
            spend_s2,
        ],
    );
    scans.store(0, Ordering::Relaxed);
    let hash_s2 = engine.submit_block(&block_s2).expect("submit s2");
    assert_eq!(
        scans.load(Ordering::Relaxed),
        0,
        "no prefix_scan during reorg submit_block(s2)"
    );

    // Reorg complete: S2 is sink, A-only UTXOs are rolled back, S2 UTXOs are live, QuHash384 matches.
    assert_eq!(engine.get_sink().expect("sink"), hash_s2);
    assert!(!engine.utxo_set().has_utxo(&out_a));
    assert!(!engine.utxo_set().has_utxo(&cb_a_op));
    assert!(!engine.utxo_set().has_utxo(&seed_op));
    assert!(!engine.utxo_set().has_utxo(&out_s));
    assert!(engine.utxo_set().has_utxo(&out_s2));

    let vs = engine.get_virtual_state().expect("vs").expect("present");
    let expected_qh = verified_quhash384_commitment(&engine);
    assert_eq!(vs.utxo_commitment, expected_qh);
    assert_eq!(
        engine.utxo_commitment(&hash_s2).expect("s2 commitment"),
        Some(expected_qh)
    );

    // Building the winning branch directly from genesis must yield the exact same QuHash384 digest and opening.
    let direct_engine = ConsensusEngine::new(params, MemoryStore::new()).expect("direct engine");
    direct_engine
        .submit_block(&seed_block)
        .expect("direct seed");
    direct_engine.submit_block(&block_s).expect("direct s");
    direct_engine.submit_block(&block_s2).expect("direct s2");
    let direct_vs = direct_engine
        .get_virtual_state()
        .expect("direct vs")
        .expect("direct vs present");
    assert_eq!(vs.utxo_commitment, direct_vs.utxo_commitment);
    let (reorg_d, reorg_o, _) = engine.export_quhash384_snapshot().expect("reorg snap");
    let (direct_d, direct_o, _) = direct_engine
        .export_quhash384_snapshot()
        .expect("direct snap");
    assert_eq!(reorg_d, direct_d);
    assert_eq!(reorg_o, direct_o);
}

#[test]
fn get_sink_tracks_virtual_selected_parent_across_blocks() {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    let engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("engine");
    let scratchpad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
    let (_sk, spk) = test_signer();
    let genesis_hdr = genesis_header(&params);
    let genesis = genesis_hdr.hash;
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = engine.calc_block_subsidy(0);

    // Before any child block, sink is genesis (not Hash::ZERO).
    assert_eq!(engine.get_sink().expect("genesis sink"), genesis);

    let a = mine_block(
        Arc::clone(&scratchpad),
        &genesis_hdr,
        base_ts,
        genesis_hdr.daa_score + 1,
        vec![make_coinbase(1, subsidy, spk.clone(), b"a")],
    );
    let hash_a = engine.submit_block(&a).expect("a");
    assert_eq!(engine.get_sink().expect("sink a"), hash_a);

    // Extend A -> A2 so A2 is strictly heavier than any depth-1 block from genesis.
    let a2 = mine_block(
        Arc::clone(&scratchpad),
        &a.header,
        base_ts + 1_000,
        a.header.daa_score + 1,
        vec![make_coinbase(2, subsidy, spk.clone(), b"a2")],
    );
    let hash_a2 = engine.submit_block(&a2).expect("a2");
    assert_eq!(engine.get_sink().expect("sink a2"), hash_a2);

    // Submit a lighter block S pointing to genesis.
    // `submit_block` must NOT overwrite virtual_state.ghostdag_data with S's ghostdag_data.
    let s = mine_block(
        scratchpad,
        &genesis_hdr,
        base_ts + 2_000,
        genesis_hdr.daa_score + 1,
        vec![make_coinbase(1, subsidy, spk, b"s")],
    );
    let _hash_s = engine.submit_block(&s).expect("s");
    assert_eq!(engine.get_sink().expect("sink stays a2"), hash_a2);
    let vs = engine.get_virtual_state().expect("vs").expect("present");
    assert_eq!(vs.ghostdag_data.selected_parent, hash_a2);
}

#[test]
fn lock_time_tx_arrival_order_determinism_under_competing_pmt_branches() {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    params.coinbase_maturity = 1;
    let (sk, spk) = test_signer();
    let genesis_hdr = genesis_header(&params);
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = 33_500_000_000_u64;

    let seed_engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("seed");
    let scratchpad = seed_engine
        .epoch_scratchpad(seed_engine.epoch_seed())
        .expect("pad");

    let cb_seed = make_coinbase(1, subsidy, spk.clone(), b"seed-pmt");
    let seed_op = TransactionOutpoint::new(cb_seed.id(), 0);
    let seed_daa = genesis_hdr.daa_score + 1;
    let seed_entry = UtxoEntry::new(subsidy, spk.clone(), seed_daa, true);
    let seed = mine_block(
        Arc::clone(&scratchpad),
        &genesis_hdr,
        base_ts,
        seed_daa,
        vec![cb_seed],
    );

    // Branch A has low timestamps: PMT(a2) stays well below `lock_time`.
    let a1 = mine_block(
        Arc::clone(&scratchpad),
        &seed.header,
        base_ts + 1_000,
        seed_daa + 1,
        vec![make_coinbase(2, subsidy, spk.clone(), b"low-a1")],
    );
    let a2 = mine_block(
        Arc::clone(&scratchpad),
        &a1.header,
        base_ts + 2_000,
        seed_daa + 2,
        vec![make_coinbase(3, subsidy, spk.clone(), b"low-a2")],
    );

    // Branch B has much higher timestamps: PMT(b2) is well above `lock_time`.
    let b1 = mine_block(
        Arc::clone(&scratchpad),
        &seed.header,
        base_ts + 500_000,
        seed_daa + 1,
        vec![make_coinbase(2, subsidy, spk.clone(), b"high-b1")],
    );
    let b2 = mine_block(
        Arc::clone(&scratchpad),
        &b1.header,
        base_ts + 600_000,
        seed_daa + 2,
        vec![make_coinbase(3, subsidy, spk.clone(), b"high-b2")],
    );

    // Lock time strictly between Branch A's PMT and Branch B's PMT.
    let lock_time = base_ts + 100_000;
    assert!(lock_time > jio_consensus_core::constants::LOCK_TIME_THRESHOLD);
    let spend_locked = sign_spend(
        &sk,
        seed_op,
        seed_entry,
        subsidy - SOMPI_PER_JIO,
        spk.clone(),
        lock_time,
    );
    let locked_tx_id = spend_locked.id();
    let a_child = mine_block(
        scratchpad,
        &a2.header,
        base_ts + 3_000,
        seed_daa + 3,
        vec![make_coinbase(4, subsidy, spk, b"low-a3"), spend_locked],
    );

    // Node 1 sees low-PMT Branch A (including a_child) BEFORE high-PMT Branch B.
    let e1 = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("e1");
    for blk in [&seed, &a1, &a2, &a_child, &b1, &b2] {
        e1.submit_block(blk).expect("submit e1");
    }

    // Node 2 sees high-PMT Branch B FIRST so old_vs.past_median_time >> lock_time when a_child arrives.
    let e2 = ConsensusEngine::new(params, MemoryStore::new()).expect("e2");
    for blk in [&seed, &b1, &b2, &a1, &a2, &a_child] {
        e2.submit_block(blk).expect("submit e2");
    }

    let acc1 = e1
        .acceptance_data(&a_child.header.hash)
        .expect("acc1")
        .expect("acc1 present");
    let acc2 = e2
        .acceptance_data(&a_child.header.hash)
        .expect("acc2")
        .expect("acc2 present");
    assert_eq!(
        acc1, acc2,
        "a_child acceptance data must not depend on arrival order"
    );
    let accepted_in_a_child: Vec<_> = acc1
        .mergeset_blocks
        .iter()
        .flat_map(|m| m.accepted_transactions.iter().map(|t| t.transaction_id))
        .collect();
    assert!(
        !accepted_in_a_child.contains(&locked_tx_id),
        "locked tx must be rejected under a2's own PMT regardless of prior high-PMT branch"
    );

    assert_eq!(
        e1.get_utxo_diff(a_child.header.hash).expect("d1"),
        e2.get_utxo_diff(a_child.header.hash).expect("d2")
    );
    assert_eq!(utxo_map(&e1), utxo_map(&e2));
    let vs1 = e1.get_virtual_state().expect("vs1").expect("vs1");
    let vs2 = e2.get_virtual_state().expect("vs2").expect("vs2");
    assert_eq!(vs1.utxo_commitment, vs2.utxo_commitment);
    assert_eq!(vs1.utxo_commitment, verified_quhash384_commitment(&e1));
}

#[test]
fn missing_block_txs_or_utxo_diff_returns_missing_block_data_error() {
    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    let engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("engine");
    let scratchpad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
    let (_sk, spk) = test_signer();
    let genesis_hdr = genesis_header(&params);
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = engine.calc_block_subsidy(0);

    let b1 = mine_block(
        Arc::clone(&scratchpad),
        &genesis_hdr,
        base_ts,
        genesis_hdr.daa_score + 1,
        vec![make_coinbase(1, subsidy, spk.clone(), b"b1")],
    );
    let b1_hash = engine.submit_block(&b1).expect("submit b1");

    // 1. Missing block_txs for a mergeset block must return MissingBlockData(missing_hash).
    let missing_hash = Hash::from_u64_word(0xDEAD_BEEF);
    let b2 = mine_block(
        Arc::clone(&scratchpad),
        &b1.header,
        base_ts + 1_000,
        b1.header.daa_score + 1,
        vec![make_coinbase(2, subsidy, spk.clone(), b"b2")],
    );
    let gd_with_missing_mergeset = GhostdagData {
        blue_score: 2,
        blue_work: b1.header.blue_work + calc_work(b1.header.bits),
        selected_parent: b1_hash,
        mergeset_blues: Arc::new(vec![b1_hash, missing_hash]),
        mergeset_reds: Arc::new(Vec::new()),
        blues_anticone_sizes: Arc::new(BlockHashMap::new()),
    };
    let qh_lock = std::sync::RwLock::new(VirtualQuHashState::new());
    let vp = VirtualProcessor::new(engine.storage(), &params, &qh_lock);
    let err = vp
        .process_block_with_pruning_point(&b2, &gd_with_missing_mergeset, params.genesis.hash)
        .expect_err("missing mergeset block_txs must fail");
    assert!(matches!(
        err,
        ConsensusError::Virtual(VirtualProcessorError::MissingBlockData(h)) if h == missing_hash
    ));

    // 2. Missing utxo_diff along selected-parent reorg path must return MissingBlockData(missing_sp).
    let missing_sp = Hash::from_u64_word(0xFEED_FACE);
    engine
        .storage()
        .ghostdag
        .insert(
            missing_sp,
            &GhostdagData {
                blue_score: 2,
                blue_work: 10.into(),
                selected_parent: b1_hash,
                mergeset_blues: Arc::new(vec![b1_hash]),
                mergeset_reds: Arc::new(Vec::new()),
                blues_anticone_sizes: Arc::new(BlockHashMap::new()),
            },
        )
        .expect("insert fake sp ghostdag");
    let mut missing_sp_hdr = b2.header.clone();
    missing_sp_hdr.hash = missing_sp;
    engine
        .storage()
        .headers
        .insert(&missing_sp_hdr)
        .expect("insert fake sp header");
    let b3 = mine_block(
        scratchpad,
        &missing_sp_hdr,
        base_ts + 2_000,
        missing_sp_hdr.daa_score + 1,
        vec![make_coinbase(3, subsidy, spk, b"b3")],
    );
    let gd_missing_sp_diff = GhostdagData {
        blue_score: 3,
        blue_work: 20.into(),
        selected_parent: missing_sp,
        mergeset_blues: Arc::new(vec![missing_sp]),
        mergeset_reds: Arc::new(Vec::new()),
        blues_anticone_sizes: Arc::new(BlockHashMap::new()),
    };
    let err2 = vp
        .process_block_with_pruning_point(&b3, &gd_missing_sp_diff, params.genesis.hash)
        .expect_err("missing sp utxo_diff must fail");
    assert!(matches!(
        err2,
        ConsensusError::Virtual(VirtualProcessorError::MissingBlockData(h)) if h == missing_sp
    ));

    // Transient DB and MissingBlockData errors must NOT be classified as validation errors.
    assert!(!VirtualProcessorError::MissingBlockData(missing_sp).is_validation_error());
    assert!(
        !VirtualProcessorError::Database(jio_database::errors::DbError::KeyNotFound)
            .is_validation_error()
    );
}

#[test]
fn quhash384_canonical_encoding_and_paper_ordering() {
    use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
    use jio_quhash::quhash384::hash_element;

    let tx_id = Hash::from_bytes([0x11_u8; 32]);
    let op = TransactionOutpoint::new(tx_id, 0x0403_0201);
    let script = vec![0x20, 0xaa, 0xbb, 0xac];
    let entry = UtxoEntry::new(
        0x0807_0605_0403_0201,
        ScriptPublicKey::new(0x0a09, script.clone()),
        0x1817_1615_1413_1211,
        true,
    );

    let encoded = encode_utxo_for_quhash384(&op, &entry);
    let mut expected = Vec::new();
    expected.extend_from_slice(&[0x11_u8; 32]); // transaction_id (32B)
    expected.extend_from_slice(&0x0403_0201_u32.to_le_bytes()); // index (u32 LE)
    expected.extend_from_slice(&0x0807_0605_0403_0201_u64.to_le_bytes()); // amount (u64 LE)
    expected.extend_from_slice(&0x1817_1615_1413_1211_u64.to_le_bytes()); // block_daa_score (u64 LE)
    expected.push(1); // is_coinbase (u8)
    expected.extend_from_slice(&0x0a09_u16.to_le_bytes()); // script_public_key.version (u16 LE)
    expected.extend_from_slice(&(script.len() as u32).to_le_bytes()); // script len (u32 LE)
    expected.extend_from_slice(&script); // script bytes
    assert_eq!(encoded, expected);

    // Paper §6.1: net removals ascending by outpoint, then net additions ascending by outpoint;
    // identical (outpoint, entry) in both remove and add cancels out as a no-op.
    let op_a = TransactionOutpoint::new(Hash::from_bytes([0x01; 32]), 0);
    let op_b = TransactionOutpoint::new(Hash::from_bytes([0x02; 32]), 0);
    let op_c = TransactionOutpoint::new(Hash::from_bytes([0x03; 32]), 0);
    let e_a = UtxoEntry::new(10, ScriptPublicKey::new(0, vec![1]), 1, false);
    let e_b = UtxoEntry::new(20, ScriptPublicKey::new(0, vec![2]), 1, false);
    let e_c = UtxoEntry::new(30, ScriptPublicKey::new(0, vec![3]), 1, false);

    let mut q_via_diff = QuHash384::new();
    q_via_diff
        .insert_digest(hash_element(&encode_utxo_for_quhash384(&op_a, &e_a)))
        .unwrap();
    q_via_diff
        .insert_digest(hash_element(&encode_utxo_for_quhash384(&op_b, &e_b)))
        .unwrap();

    let mut q_manual = q_via_diff.clone();
    // Manual Paper §6.1 order: remove op_a (op_b cancels out!), then add op_c.
    q_manual
        .remove_digest(&hash_element(&encode_utxo_for_quhash384(&op_a, &e_a)))
        .unwrap();
    q_manual
        .insert_digest(hash_element(&encode_utxo_for_quhash384(&op_c, &e_c)))
        .unwrap();

    let mut diff = UtxoDiff::default();
    diff.remove.insert(op_b, e_b.clone());
    diff.add.insert(op_b, e_b);
    diff.remove.insert(op_a, e_a);
    diff.add.insert(op_c, e_c);
    apply_utxo_diff_to_quhash384(&mut q_via_diff, &diff).unwrap();
    assert_eq!(q_via_diff.commitment(), q_manual.commitment());
    assert_eq!(q_via_diff.open(), q_manual.open());
}

#[test]
fn compute_selected_chain_diff_terminates_on_cycle() {
    let params = MAINNET_PARAMS;
    let engine = ConsensusEngine::new(params, MemoryStore::new()).expect("engine");
    let gd_store = &engine.storage().ghostdag;

    let a = Hash::from_u64_word(10);
    let b = Hash::from_u64_word(11);
    let c = Hash::from_u64_word(12);
    let self_loop = Hash::from_u64_word(13);

    gd_store
        .insert(
            a,
            &GhostdagData {
                blue_score: 5,
                selected_parent: b,
                ..GhostdagData::default()
            },
        )
        .expect("insert a");
    gd_store
        .insert(
            b,
            &GhostdagData {
                blue_score: 4,
                selected_parent: a,
                ..GhostdagData::default()
            },
        )
        .expect("insert b");
    gd_store
        .insert(
            c,
            &GhostdagData {
                blue_score: 1,
                selected_parent: Hash::ZERO,
                ..GhostdagData::default()
            },
        )
        .expect("insert c");
    gd_store
        .insert(
            self_loop,
            &GhostdagData {
                blue_score: 3,
                selected_parent: self_loop,
                ..GhostdagData::default()
            },
        )
        .expect("insert self_loop");

    let err = compute_selected_chain_diff(gd_store, a, c).expect_err("2-cycle must error");
    assert!(matches!(err, VirtualProcessorError::CycleDetected(_)));

    let err_self =
        compute_selected_chain_diff(gd_store, self_loop, c).expect_err("self-loop must error");
    assert_eq!(err_self, VirtualProcessorError::CycleDetected(self_loop));
}

#[test]
fn virtual_transition_commits_all_four_stores_in_single_write_batch() {
    struct BatchCounterStore {
        inner: MemoryStore,
        batches: Arc<AtomicUsize>,
    }

    impl KeyValueStore for BatchCounterStore {
        fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
            self.inner.get(key)
        }

        fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
            self.inner.put(key, value)
        }

        fn delete(&self, key: &[u8]) -> Result<(), DbError> {
            self.inner.delete(key)
        }

        fn contains(&self, key: &[u8]) -> Result<bool, DbError> {
            self.inner.contains(key)
        }

        fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
            self.batches.fetch_add(1, Ordering::Relaxed);
            self.inner.write_batch(batch)
        }

        fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
            self.inner.prefix_scan(prefix)
        }
    }

    let mut params = MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    let batches = Arc::new(AtomicUsize::new(0));
    let engine = ConsensusEngine::new(
        params.clone(),
        BatchCounterStore {
            inner: MemoryStore::new(),
            batches: Arc::clone(&batches),
        },
    )
    .expect("engine");
    let scratchpad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
    let (_sk, spk) = test_signer();
    let genesis_hdr = genesis_header(&params);
    let base_ts = params.genesis.timestamp + 1_000;
    let subsidy = engine.calc_block_subsidy(0);

    let b1 = mine_block(
        scratchpad,
        &genesis_hdr,
        base_ts,
        genesis_hdr.daa_score + 1,
        vec![make_coinbase(1, subsidy, spk, b"atomic-b1")],
    );
    batches.store(0, Ordering::Relaxed);
    let b1_hash = engine.submit_block(&b1).expect("submit b1");

    // All 4 virtual stores (utxo_set, utxo_diffs, utxo_commitments, virtual_state) must commit
    // in exactly ONE WriteBatch, with zero redundant second virtual_state write.
    assert_eq!(batches.load(Ordering::Relaxed), 1);
    let vs = engine.get_virtual_state().expect("vs").expect("present");
    assert_eq!(vs.ghostdag_data.selected_parent, b1_hash);
    assert_eq!(vs.daa_score, b1.header.daa_score);
    assert_eq!(vs.utxo_commitment, verified_quhash384_commitment(&engine));
    assert_eq!(
        engine.utxo_commitment(&b1_hash).expect("commitment"),
        Some(vs.utxo_commitment)
    );
}
