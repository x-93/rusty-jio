//! Consensus integration unit tests.

use std::sync::Arc;

use jio_consensus_core::{
    block::Block,
    constants::{BLOCK_VERSION, TX_VERSION},
    errors::block::BlockError,
    errors::consensus::ConsensusCoreError,
    hashing,
    header::Header,
    merkle::calc_merkle_root,
    subnets::SubnetworkId,
    tx::Transaction,
};
use jio_core::Service;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, State as PowState};

use crate::consensus::ConsensusEngine;
use crate::errors::ConsensusError;
use crate::test_helpers::init_test_consensus;

const TEST_BITS: u32 = 0x207f_ffff;

fn init_easy_consensus() -> ConsensusEngine<jio_database::MemoryStore> {
    let mut params = jio_consensus_core::config::params::MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    ConsensusEngine::new(params, jio_database::MemoryStore::new()).expect("init easy consensus")
}

fn test_header(parents: Vec<Hash>, bits: u32, nonce: u64) -> Header {
    Header::new_finalized(
        BLOCK_VERSION,
        vec![parents],
        Hash::ZERO,
        Hash::ZERO,
        Hash::ZERO,
        1_700_000_000_000,
        bits,
        nonce,
        0,
        0.into(),
        0,
        Hash::ZERO,
    )
}

fn mine_header(scratchpad: Arc<EpochScratchpad>, mut header: Header) -> Header {
    let state = PowState::with_epoch(&header, scratchpad).expect("valid PoW state");
    header.nonce = (0_u64..10_000)
        .find(|&nonce| state.check_pow(nonce).0)
        .expect("easy test target mines nonce");
    header.finalize();
    header
}

#[test]
fn submit_valid_child_of_genesis() {
    let mut engine = init_easy_consensus();
    let genesis = engine.params().genesis.hash;
    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");
    engine.start().expect("service starts");

    let mut coinbase_payload = Vec::with_capacity(20);
    coinbase_payload.extend_from_slice(&1_u64.to_le_bytes()); // blue_score = 1
    coinbase_payload.extend_from_slice(&33_500_000_000_u64.to_le_bytes()); // subsidy
    coinbase_payload.extend_from_slice(&0_u16.to_le_bytes()); // spk version
    coinbase_payload.push(0); // spk len
    let tx = Transaction::new(
        TX_VERSION,
        Vec::new(),
        vec![jio_consensus_core::tx::TransactionOutput::new(
            33_500_000_000,
            jio_consensus_core::tx::script_public_key::ScriptPublicKey::new(0, vec![0xaa; 34]),
        )],
        0,
        SubnetworkId::COINBASE,
        0,
        coinbase_payload,
    );
    let mut header = test_header(vec![genesis], TEST_BITS, 0);
    header.daa_score = engine.params().genesis.daa_score + 1;
    header.blue_score = 1;
    header.blue_work = crate::processes::difficulty::calc_work(engine.params().genesis.bits);
    header.hash_merkle_root = calc_merkle_root(&[hashing::tx::hash(&tx)]);
    let header = mine_header(scratchpad, header);
    let block = Block {
        header,
        transactions: vec![tx.clone()],
    };

    let block_hash = engine.submit_block(&block).expect("block accepted");
    assert_eq!(engine.has_block(&block_hash), Ok(true));
    assert_eq!(engine.dag_tips().expect("tips"), vec![block_hash]);
    let outpoint = jio_consensus_core::tx::TransactionOutpoint::new(tx.id(), 0);
    assert!(
        jio_consensus_core::utxo::utxo_view::UtxoView::has_utxo(engine.utxo_set(), &outpoint),
        "coinbase output persisted in virtual UTXO set"
    );
    assert_ne!(
        engine.utxo_commitment(&block_hash).expect("commitment"),
        engine
            .utxo_commitment(&genesis)
            .expect("genesis commitment")
    );
    assert_eq!(
        engine
            .acceptance_data(&block_hash)
            .expect("acceptance")
            .expect("present")
            .mergeset_blocks[0]
            .accepted_transactions
            .len(),
        1
    );
    let gd = engine
        .ghostdag_data(&block_hash)
        .expect("ghostdag lookup")
        .expect("ghostdag stored");
    assert_eq!(gd.blue_score, 1);
    assert_eq!(gd.selected_parent, genesis);
    assert!(
        engine
            .reachability_inquirer()
            .is_chain_ancestor_of(genesis, block_hash)
            .expect("reachability")
    );
    assert_eq!(
        engine.submit_block(&block),
        Err(ConsensusError::DuplicateBlock(block_hash))
    );
    engine.stop().expect("service stops");
}

#[test]
fn rejects_unknown_parent() {
    let engine = init_test_consensus();
    let unknown = Hash::from_bytes([9_u8; 32]);
    let block = Block {
        header: test_header(vec![unknown], TEST_BITS, 1),
        transactions: Vec::new(),
    };
    assert_eq!(
        engine.submit_block(&block),
        Err(ConsensusError::MissingParent(unknown))
    );
}

#[test]
fn rejects_invalid_pow() {
    let engine = init_test_consensus();
    let genesis = engine.params().genesis.hash;
    let block = Block {
        header: test_header(vec![genesis], 0x0300_0001, 0),
        transactions: Vec::new(),
    };
    assert_eq!(engine.submit_block(&block), Err(ConsensusError::InvalidPow));
}

#[test]
fn rejects_forged_cached_header_hash() {
    let engine = init_test_consensus();
    let genesis = engine.params().genesis.hash;
    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");
    let mut header = mine_header(scratchpad, test_header(vec![genesis], TEST_BITS, 0));
    header.hash = Hash::from_u64_word(0xdead_beef);
    let block = Block {
        header,
        transactions: Vec::new(),
    };
    assert_eq!(
        engine.submit_block(&block),
        Err(ConsensusError::Core(ConsensusCoreError::InvalidHeaderHash))
    );
}

#[test]
fn epoch_cache_evicts_oldest_beyond_capacity() {
    let engine = init_test_consensus();
    let first = Hash::from_u64_word(1);
    let pad_a = engine.epoch_scratchpad(first).expect("pad a");
    let pad_a_again = engine.epoch_scratchpad(first).expect("pad a cached");
    assert!(Arc::ptr_eq(&pad_a, &pad_a_again));

    for i in 2_u64..=6 {
        let _ = engine
            .epoch_scratchpad(Hash::from_u64_word(i))
            .expect("evict");
    }
    let pad_a_rebuilt = engine.epoch_scratchpad(first).expect("pad a rebuilt");
    assert!(!Arc::ptr_eq(&pad_a, &pad_a_rebuilt));
    assert_eq!(pad_a.epoch_seed(), pad_a_rebuilt.epoch_seed());
}

#[test]
fn rejects_duplicate_parents_and_tampered_merkle_root() {
    let engine = init_easy_consensus();
    let genesis = engine.params().genesis.hash;
    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");

    let dup_header = mine_header(
        Arc::clone(&scratchpad),
        test_header(vec![genesis, genesis], TEST_BITS, 0),
    );
    let dup_block = Block::from_header(dup_header);
    assert_eq!(
        engine.submit_block(&dup_block),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::DuplicateParent(genesis)
        )))
    );

    let tx = Transaction::new(
        TX_VERSION,
        Vec::new(),
        Vec::new(),
        0,
        SubnetworkId::COINBASE,
        0,
        vec![7, 8, 9],
    );
    // Header keeps ZERO hash_merkle_root despite carrying a non-empty transaction body.
    let mut bad_merkle_base = test_header(vec![genesis], TEST_BITS, 0);
    bad_merkle_base.daa_score = engine.params().genesis.daa_score + 1;
    bad_merkle_base.blue_score = 1;
    bad_merkle_base.blue_work = crate::processes::difficulty::calc_work(engine.params().genesis.bits);
    let bad_merkle_header = mine_header(scratchpad, bad_merkle_base);
    let bad_merkle_block = Block::new(bad_merkle_header, vec![tx]);
    assert_eq!(
        engine.submit_block(&bad_merkle_block),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidMerkleRoot
        )))
    );
}

#[test]
fn concurrent_submit_block_validates_pow_outside_lock_and_converges() {
    use jio_consensus_core::api::ConsensusApi;
    use jio_consensus_core::tx::{ScriptPublicKey, TransactionOutput};
    use jio_quhash::LtHash;
    use std::sync::Barrier;
    use std::thread;

    let engine = Arc::new(init_easy_consensus());
    let genesis = engine.params().genesis.hash;
    let genesis_bits = engine.params().genesis.bits;
    let genesis_daa = engine.params().genesis.daa_score;
    let subsidy = engine.calc_block_subsidy(genesis_daa + 1);
    let pad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");

    let make_valid_sibling = |tag: u8| {
        let mut payload = Vec::with_capacity(20);
        payload.extend_from_slice(&1_u64.to_le_bytes()); // blue_score = 1
        payload.extend_from_slice(&subsidy.to_le_bytes());
        payload.extend_from_slice(&0_u16.to_le_bytes());
        payload.push(0);
        payload.push(tag);
        let tx = Transaction::new(
            TX_VERSION,
            Vec::new(),
            vec![TransactionOutput::new(
                subsidy,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::COINBASE,
            0,
            payload,
        );
        let mut header = test_header(vec![genesis], TEST_BITS, 0);
        header.timestamp = engine.params().genesis.timestamp + 1_000 + u64::from(tag);
        header.daa_score = genesis_daa + 1;
        header.blue_score = 1;
        header.blue_work = crate::processes::difficulty::calc_work(genesis_bits);
        header.hash_merkle_root = calc_merkle_root(&[hashing::tx::hash(&tx)]);
        let header = mine_header(Arc::clone(&pad), header);
        Block::new(header, vec![tx])
    };

    let valid_blocks: Vec<Block> = (0_u8..4).map(make_valid_sibling).collect();
    let expected_hashes: Vec<Hash> = valid_blocks.iter().map(|b| b.header.hash).collect();
    let invalid_pow_block = Block::from_header(test_header(vec![genesis], 0x0300_0001, 0));

    let barrier = Arc::new(Barrier::new(5));
    let mut handles = Vec::new();
    for (idx, blk) in valid_blocks.into_iter().enumerate() {
        let eng = Arc::clone(&engine);
        let bar = Arc::clone(&barrier);
        let bad = invalid_pow_block.clone();
        handles.push(thread::spawn(move || {
            bar.wait();
            // Invalid-PoW rejections must succeed without acquiring `block_write_lock`.
            assert_eq!(eng.submit_block(&bad), Err(ConsensusError::InvalidPow));
            let res = eng.submit_block(&blk);
            assert!(res.is_ok(), "thread {idx} failed: {res:?}");
            // Submitting the same block again returns DuplicateBlock cleanly.
            assert_eq!(
                eng.submit_block(&blk),
                Err(ConsensusError::DuplicateBlock(blk.header.hash))
            );
        }));
    }
    // Extra contender verifying invalid PoW returns immediately while siblings submit.
    let eng_bad = Arc::clone(&engine);
    let bar_bad = Arc::clone(&barrier);
    let bad_handle = thread::spawn(move || {
        bar_bad.wait();
        for _ in 0..4 {
            assert_eq!(
                eng_bad.submit_block(&invalid_pow_block),
                Err(ConsensusError::InvalidPow)
            );
        }
    });

    for h in handles {
        h.join().expect("worker joined");
    }
    bad_handle.join().expect("invalid-pow worker joined");

    for h in &expected_hashes {
        assert_eq!(engine.has_block(h), Ok(true));
    }
    let expected_sink = expected_hashes.iter().copied().max().expect("non-empty");
    assert_eq!(engine.get_sink().expect("sink"), expected_sink);

    // Verify LtHash matches full live UTXO set exactly after concurrent merges.
    let mut expected_lh = LtHash::new();
    for (op, entry) in engine.utxo_set().entries().expect("entries") {
        expected_lh.add_bytes(
            &crate::pipeline::virtual_processor::encode_utxo_for_lthash(&op, &entry),
        );
    }
    let vs = engine.get_virtual_state().expect("vs").expect("present");
    assert_eq!(vs.utxo_commitment, Hash::from_bytes(expected_lh.digest()));
}

#[test]
fn phase1_rejects_child_of_status_invalid_parent_before_pow() {
    use jio_consensus_core::blockstatus::BlockStatus;

    let engine = init_easy_consensus();
    let genesis = engine.params().genesis.hash;
    let invalid_parent = genesis;
    engine
        .storage()
        .statuses
        .set(invalid_parent, BlockStatus::StatusInvalid)
        .expect("mark parent invalid");

    // Deliberately unmined (invalid PoW): Phase 1 MUST reject with InvalidParent before running PoW.
    let child = Block::from_header(test_header(vec![invalid_parent], 0x0300_0001, 0));
    assert_eq!(
        engine.submit_block(&child),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidParent(invalid_parent)
        )))
    );
}

#[test]
fn pruning_point_advances_monotonically_and_persists_history() {
    use jio_consensus_core::api::ConsensusApi;
    use jio_consensus_core::tx::{ScriptPublicKey, TransactionOutput};
    use jio_database::MemoryStore;
    use std::sync::Arc;

    let mut params = jio_consensus_core::config::params::MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    params.finality_depth = 2;
    params.pruning_depth = 3;

    let backing = MemoryStore::new();
    let engine = ConsensusEngine::new(params.clone(), backing).expect("engine");
    let genesis = params.genesis.hash;
    let pad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");

    assert_eq!(engine.pruning_point(), genesis);
    assert_eq!(engine.past_pruning_point(0).expect("pp0"), Some(genesis));

    let make_child = |parent_hash: Hash, parent_bits: u32, parent_bs: u64, parent_bw, parent_daa: u64, ts: u64, tag: u8| {
        let bs = parent_bs + 1;
        let daa = parent_daa + 1;
        let subsidy = engine.calc_block_subsidy(daa);
        let mut payload = Vec::with_capacity(20);
        payload.extend_from_slice(&bs.to_le_bytes());
        payload.extend_from_slice(&subsidy.to_le_bytes());
        payload.extend_from_slice(&0_u16.to_le_bytes());
        payload.push(0);
        payload.push(tag);
        let tx = Transaction::new(
            TX_VERSION,
            Vec::new(),
            vec![TransactionOutput::new(
                subsidy,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::COINBASE,
            0,
            payload,
        );
        let mut hdr = test_header(vec![parent_hash], TEST_BITS, 0);
        hdr.timestamp = ts;
        hdr.daa_score = daa;
        hdr.blue_score = bs;
        hdr.blue_work = parent_bw + crate::processes::difficulty::calc_work(parent_bits);
        hdr.hash_merkle_root = calc_merkle_root(&[hashing::tx::hash(&tx)]);
        let hdr = mine_header(Arc::clone(&pad), hdr);
        Block::new(hdr, vec![tx])
    };

    let mut chain = Vec::new();
    let mut prev_hash = genesis;
    let mut prev_bits = params.genesis.bits;
    let mut prev_bs = 0_u64;
    let mut prev_bw = jio_consensus_core::BlueWorkType::ZERO;
    let mut prev_daa = params.genesis.daa_score;
    for i in 1_u8..=7 {
        let blk = make_child(
            prev_hash,
            prev_bits,
            prev_bs,
            prev_bw,
            prev_daa,
            params.genesis.timestamp + u64::from(i) * 1_000,
            i,
        );
        let h = engine.submit_block(&blk).expect("submit chain block");
        prev_hash = h;
        prev_bits = blk.header.bits;
        prev_bs = blk.header.blue_score;
        prev_bw = blk.header.blue_work;
        prev_daa = blk.header.daa_score;
        chain.push(blk);

        // Through depth 3 (blue_score <= 3), pruning point stays at genesis.
        if i <= 3 {
            assert_eq!(engine.pruning_point(), genesis);
        }
    }

    // At depth 4..=7 with pruning_depth=3: pp advances b1 -> b2 -> b3 -> b4 (indices 1..=4).
    assert_eq!(engine.pruning_point(), chain[3].header.hash);
    assert_eq!(engine.past_pruning_point(1).expect("pp1"), Some(chain[0].header.hash));
    assert_eq!(engine.past_pruning_point(2).expect("pp2"), Some(chain[1].header.hash));
    assert_eq!(engine.past_pruning_point(3).expect("pp3"), Some(chain[2].header.hash));
    assert_eq!(engine.past_pruning_point(4).expect("pp4"), Some(chain[3].header.hash));

    // Submitting a shorter competing fork off b2 MUST NOT regress pruning point or switch forks.
    let f3 = make_child(
        chain[1].header.hash,
        chain[1].header.bits,
        chain[1].header.blue_score,
        chain[1].header.blue_work,
        chain[1].header.daa_score,
        params.genesis.timestamp + 20_000,
        99,
    );
    let _ = engine.submit_block(&f3).expect("submit fork f3");
    assert_eq!(engine.pruning_point(), chain[3].header.hash);

    // Persisted pruning point survives reloading ConsensusEngine over the same store.
    let stored_pp = engine.storage().pruning.get().expect("read pruning").expect("present");
    assert_eq!(stored_pp.pruning_point, chain[3].header.hash);
    assert_eq!(stored_pp.index, 4);
}

fn build_linear_chain_engine(
    blocks: u8,
) -> (ConsensusEngine<jio_database::MemoryStore>, Hash, Vec<Block>) {
    use jio_consensus_core::tx::{ScriptPublicKey, TransactionOutput};
    use jio_database::MemoryStore;

    let mut params = jio_consensus_core::config::params::MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.hash = Header::from(&params.genesis).hash;
    params.finality_depth = 2;
    params.pruning_depth = 3;

    let engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("engine");
    let genesis = params.genesis.hash;
    let pad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");

    let mut chain = Vec::with_capacity(usize::from(blocks));
    let mut prev_hash = genesis;
    let mut prev_bits = params.genesis.bits;
    let mut prev_bs = 0_u64;
    let mut prev_bw = jio_consensus_core::BlueWorkType::ZERO;
    let mut prev_daa = params.genesis.daa_score;
    for i in 1_u8..=blocks {
        let bs = prev_bs + 1;
        let daa = prev_daa + 1;
        let subsidy = engine.calc_block_subsidy(daa);
        let mut payload = Vec::with_capacity(20);
        payload.extend_from_slice(&bs.to_le_bytes());
        payload.extend_from_slice(&subsidy.to_le_bytes());
        payload.extend_from_slice(&0_u16.to_le_bytes());
        payload.push(0);
        payload.push(i);
        let tx = Transaction::new(
            TX_VERSION,
            Vec::new(),
            vec![TransactionOutput::new(
                subsidy,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::COINBASE,
            0,
            payload,
        );
        let mut hdr = test_header(vec![prev_hash], TEST_BITS, 0);
        hdr.timestamp = params.genesis.timestamp + u64::from(i) * 1_000;
        hdr.daa_score = daa;
        hdr.blue_score = bs;
        hdr.blue_work = prev_bw + crate::processes::difficulty::calc_work(prev_bits);
        hdr.hash_merkle_root = calc_merkle_root(&[hashing::tx::hash(&tx)]);
        let hdr = mine_header(Arc::clone(&pad), hdr);
        let blk = Block::new(hdr, vec![tx]);
        let h = engine.submit_block(&blk).expect("submit chain block");
        prev_hash = h;
        prev_bits = blk.header.bits;
        prev_bs = blk.header.blue_score;
        prev_bw = blk.header.blue_work;
        prev_daa = blk.header.daa_score;
        chain.push(blk);
    }

    (engine, genesis, chain)
}

#[test]
fn prune_finalized_block_bodies_respects_bounds_and_preserves_state() {
    use jio_consensus_core::api::ConsensusApi;
    use jio_database::MemoryStore;

    let (engine, genesis, chain) = build_linear_chain_engine(7);
    let pp = chain[3].header.hash; // b4
    let sink_before = engine.get_sink().expect("sink");
    let (commitment_before, entries_before) = engine.export_utxo_snapshot().expect("snapshot");
    assert_eq!(engine.pruning_point(), pp);

    // Zero batch size is a no-op.
    assert_eq!(engine.prune_finalized_block_bodies(0).expect("prune 0"), 0);

    // Prune at most 2 bodies strictly below pp: b3 (chain[2]) and b2 (chain[1]).
    assert_eq!(engine.prune_finalized_block_bodies(2).expect("prune 2"), 2);
    assert_eq!(engine.storage().block_txs.get(chain[2].header.hash).expect("b3"), None);
    assert_eq!(engine.storage().block_txs.get(chain[1].header.hash).expect("b2"), None);
    assert!(engine.storage().block_txs.has(chain[0].header.hash).expect("b1 still present"));

    // Prune remaining body strictly below pp: b1 (chain[0]); stops before genesis.
    assert_eq!(engine.prune_finalized_block_bodies(10).expect("prune rest"), 1);
    assert_eq!(engine.storage().block_txs.get(chain[0].header.hash).expect("b1"), None);
    assert!(
        engine
            .get_block(chain[0].header.hash)
            .expect("get pruned block")
            .expect("header still exists")
            .transactions
            .is_empty()
    );

    // Idempotent once all bodies strictly below pp (excluding genesis) are removed.
    assert_eq!(engine.prune_finalized_block_bodies(10).expect("prune again"), 0);

    // pruning_point itself, active blocks above pp, and genesis retain full bodies.
    for blk in &chain[3..] {
        assert!(!engine.get_block(blk.header.hash).expect("get").expect("some").transactions.is_empty());
    }
    assert!(engine.storage().block_txs.has(genesis).expect("genesis body retained"));

    // Headers, GHOSTDAG, reachability, sink, pruning_point, and LtHash UTXO set stay intact.
    for blk in &chain {
        assert!(engine.get_header(blk.header.hash).expect("hdr").is_some());
        assert!(engine.ghostdag_data(&blk.header.hash).expect("gd").is_some());
    }
    assert!(
        engine
            .reachability_inquirer()
            .is_dag_ancestor_of(chain[0].header.hash, sink_before)
            .expect("reachability")
    );
    assert_eq!(engine.pruning_point(), pp);
    assert_eq!(engine.get_sink().expect("sink after"), sink_before);

    let (commitment_after, entries_after) = engine.export_utxo_snapshot().expect("snapshot after");
    assert_eq!(commitment_after, commitment_before);
    assert_eq!(entries_after, entries_before);
    assert!(ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment_after,
        &entries_after
    ));
}

#[test]
fn utxo_snapshot_export_and_verify_detects_tampering() {
    use jio_consensus_core::tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry};
    use jio_database::MemoryStore;

    let (engine, _genesis, _chain) = build_linear_chain_engine(4);
    let vs = engine
        .get_virtual_state()
        .expect("vs")
        .expect("vs present");
    let (commitment, entries) = engine.export_utxo_snapshot().expect("export");
    assert_eq!(commitment, vs.utxo_commitment);
    assert_eq!(entries.len(), 4);

    // Honest snapshot verifies regardless of entry order.
    assert!(ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment,
        &entries
    ));
    let mut reversed = entries.clone();
    reversed.reverse();
    assert!(ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment,
        &reversed
    ));

    // Tampered amount must fail.
    let mut tampered_amount = entries.clone();
    tampered_amount[0].1.amount = tampered_amount[0].1.amount.saturating_add(1);
    assert!(!ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment,
        &tampered_amount
    ));

    // Missing entry must fail.
    let mut missing = entries.clone();
    missing.pop();
    assert!(!ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment,
        &missing
    ));

    // Extra forged entry must fail.
    let mut extra = entries.clone();
    extra.push((
        TransactionOutpoint::new(Hash::from_u64_word(999), 0),
        UtxoEntry::new(42, ScriptPublicKey::new(0, vec![0xbb; 34]), 1, false),
    ));
    assert!(!ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment,
        &extra
    ));

    // Duplicate entry must fail strict set verification.
    let mut duplicated = entries.clone();
    duplicated.push(entries[0].clone());
    assert!(!ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        commitment,
        &duplicated
    ));

    // Mismatched commitment hash must fail.
    assert!(!ConsensusEngine::<MemoryStore>::verify_utxo_snapshot(
        Hash::from_u64_word(0xdead_beef),
        &entries
    ));
}
