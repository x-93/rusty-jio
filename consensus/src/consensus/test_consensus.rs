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

use crate::errors::ConsensusError;
use crate::test_helpers::init_test_consensus;

const TEST_BITS: u32 = 0x207f_ffff;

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
    let mut engine = init_test_consensus();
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
    let genesis_commitment = engine
        .utxo_commitment(&genesis)
        .expect("genesis commitment lookup")
        .expect("genesis commitment present");
    let mut header = test_header(vec![genesis], TEST_BITS, 0);
    header.daa_score = 1;
    header.blue_score = 1;
    header.blue_work = crate::processes::difficulty::calc_work(engine.params().genesis.bits);
    header.hash_merkle_root = calc_merkle_root(&[hashing::tx::hash(&tx)]);
    header.accepted_id_merkle_root = calc_merkle_root(&[tx.id()]);
    header.utxo_commitment = genesis_commitment;
    header.pruning_point = genesis;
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
    let engine = init_test_consensus();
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
    let genesis_commitment = engine
        .utxo_commitment(&genesis)
        .expect("genesis commitment lookup")
        .expect("genesis commitment present");
    // Header keeps ZERO hash_merkle_root despite carrying a non-empty transaction body.
    let mut bad_merkle_base = test_header(vec![genesis], TEST_BITS, 0);
    bad_merkle_base.daa_score = 1;
    bad_merkle_base.blue_score = 1;
    bad_merkle_base.blue_work = crate::processes::difficulty::calc_work(engine.params().genesis.bits);
    bad_merkle_base.utxo_commitment = genesis_commitment;
    bad_merkle_base.pruning_point = genesis;
    let bad_merkle_header = mine_header(scratchpad, bad_merkle_base);
    let bad_merkle_block = Block::new(bad_merkle_header, vec![tx]);
    assert_eq!(
        engine.submit_block(&bad_merkle_block),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidMerkleRoot
        )))
    );
}

fn make_coinbase_tx(blue_score: u64, reward: u64, tag: u8) -> Transaction {
    let mut payload = Vec::with_capacity(21);
    payload.extend_from_slice(&blue_score.to_le_bytes());
    payload.extend_from_slice(&reward.to_le_bytes());
    payload.extend_from_slice(&0_u16.to_le_bytes()); // spk version
    payload.push(0); // spk len
    Transaction::new(
        TX_VERSION,
        Vec::new(),
        vec![jio_consensus_core::tx::TransactionOutput::new(
            reward,
            jio_consensus_core::tx::script_public_key::ScriptPublicKey::new(0, vec![tag; 34]),
        )],
        0,
        SubnetworkId::COINBASE,
        0,
        payload,
    )
}

fn init_custom_test_consensus(
    mutate: impl FnOnce(&mut jio_consensus_core::config::params::Params),
) -> crate::consensus::ConsensusEngine<jio_database::MemoryStore> {
    let mut params = jio_consensus_core::config::params::MAINNET_PARAMS;
    params.genesis.bits = TEST_BITS;
    params.genesis.daa_score = 0;
    mutate(&mut params);
    params.genesis.hash = Header::from(&params.genesis).hash;
    crate::consensus::ConsensusEngine::new(params, jio_database::MemoryStore::new())
        .expect("init custom test consensus")
}

fn build_block_with_parents(
    engine: &crate::consensus::ConsensusEngine<jio_database::MemoryStore>,
    parents: Vec<Hash>,
    timestamp: u64,
    txs: Vec<Transaction>,
) -> Block {
    use crate::model::services::reachability::DbReachabilityService;
    use crate::processes::ghostdag::protocol::GhostdagManager;
    use crate::processes::window::compute_window_state;

    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");
    let gd_manager = GhostdagManager::new(
        engine.params().genesis.hash,
        engine.params().ghostdag_k,
        Arc::clone(&engine.storage().ghostdag),
        Arc::clone(&engine.storage().relations),
        Arc::clone(&engine.storage().headers),
        DbReachabilityService::new(Arc::clone(&engine.storage().reachability)),
    );
    let gd = gd_manager.ghostdag(&parents, None).expect("ghostdag");
    let sp = gd.selected_parent;
    let sp_compact = engine
        .storage()
        .headers
        .get_compact(sp)
        .expect("compact lookup")
        .expect("sp compact");
    let (expected_bits, _) = compute_window_state(
        &engine.storage().headers,
        &engine.storage().ghostdag,
        engine.params(),
        sp,
        sp_compact.daa_score,
        sp_compact.bits,
    )
    .expect("window state");
    let sp_commitment = engine
        .utxo_commitment(&sp)
        .expect("commitment lookup")
        .or_else(|| {
            engine
                .utxo_commitment(&engine.params().genesis.hash)
                .expect("genesis commitment lookup")
        })
        .expect("commitment present");
    let tx_hashes: Vec<Hash> = txs.iter().map(hashing::tx::hash).collect();
    let tx_ids: Vec<Hash> = txs.iter().map(Transaction::id).collect();
    let mut header = test_header(parents, expected_bits, 0);
    header.timestamp = timestamp;
    header.daa_score = sp_compact.daa_score.saturating_add(gd.mergeset_size() as u64);
    header.blue_score = gd.blue_score;
    header.blue_work = gd.blue_work;
    header.hash_merkle_root = calc_merkle_root(&tx_hashes);
    header.accepted_id_merkle_root = calc_merkle_root(&tx_ids);
    header.utxo_commitment = sp_commitment;
    header.pruning_point = engine.params().genesis.hash;
    header = mine_header(scratchpad, header);
    Block::new(header, txs)
}

fn assert_block_completely_absent(
    engine: &crate::consensus::ConsensusEngine<jio_database::MemoryStore>,
    parent: Hash,
    hash: Hash,
) {
    assert_eq!(engine.has_block(&hash), Ok(false));
    assert_eq!(engine.get_header(hash), Ok(None));
    assert_eq!(engine.get_block(hash), Ok(None));
    assert_eq!(engine.ghostdag_data(&hash), Ok(None));
    assert_eq!(engine.get_block_status(hash), Ok(None));
    assert_eq!(engine.get_utxo_diff(hash), Ok(None));
    assert_eq!(engine.utxo_commitment(&hash), Ok(None));
    assert_eq!(engine.acceptance_data(&hash), Ok(None));
    assert_eq!(engine.storage().reachability.get(hash), Ok(None));
    assert_eq!(engine.storage().block_txs.get(hash), Ok(None));
    assert!(
        !engine
            .get_children(parent)
            .expect("children lookup")
            .contains(&hash),
        "rejected block must not be linked in relations"
    );
}

#[test]
fn atomic_submit_block_rollback_leaves_no_poisoned_state() {
    use jio_consensus_core::errors::coinbase::CoinbaseError;
    use jio_consensus_core::tx::{TransactionInput, TransactionOutpoint};

    let engine = init_test_consensus();
    let genesis = engine.params().genesis.hash;
    let genesis_ts = engine.params().genesis.timestamp;
    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");
    let vs_before = engine.virtual_state().expect("vs").expect("vs present");
    let tips_before = engine.dag_tips().expect("tips");

    // 1. Invalid body: EmptyTransactions (header passes PoW + header checks).
    let empty_body = build_block_with_parents(&engine, vec![genesis], genesis_ts + 1_000, vec![]);
    let empty_hash = empty_body.header.hash;
    assert_eq!(
        engine.submit_block(&empty_body),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::EmptyTransactions
        )))
    );
    assert_block_completely_absent(&engine, genesis, empty_hash);

    // 2. Invalid accepted_id_merkle_root.
    let cb_ok = make_coinbase_tx(1, engine.calc_block_subsidy(1), 0x11);
    let mut bad_accepted =
        build_block_with_parents(&engine, vec![genesis], genesis_ts + 2_000, vec![cb_ok]);
    let expected_accepted = bad_accepted.header.accepted_id_merkle_root;
    bad_accepted.header.accepted_id_merkle_root = Hash::from_u64_word(0xbeef_1234);
    bad_accepted.header = mine_header(Arc::clone(&scratchpad), bad_accepted.header);
    let bad_accepted_hash = bad_accepted.header.hash;
    assert_eq!(
        engine.submit_block(&bad_accepted),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidAcceptedIdMerkleRoot {
                got: Hash::from_u64_word(0xbeef_1234),
                expected: expected_accepted,
            }
        )))
    );
    assert_block_completely_absent(&engine, genesis, bad_accepted_hash);

    // 3. Invalid coinbase (subsidy exceeded by 1 sompi).
    let max_subsidy = engine.calc_block_subsidy(1);
    let cb_excess = make_coinbase_tx(1, max_subsidy + 1, 0x22);
    let bad_cb =
        build_block_with_parents(&engine, vec![genesis], genesis_ts + 3_000, vec![cb_excess]);
    let bad_cb_hash = bad_cb.header.hash;
    assert_eq!(
        engine.submit_block(&bad_cb),
        Err(ConsensusError::Core(ConsensusCoreError::Coinbase(
            CoinbaseError::RewardAboveMax {
                got: max_subsidy + 1,
                max: max_subsidy,
            }
        )))
    );
    assert_block_completely_absent(&engine, genesis, bad_cb_hash);

    // 4. Invalid UTXO acceptance claim (non-coinbase tx spends nonexistent outpoint, so it is
    //    skipped by UTXO resolution and cannot appear in accepted_id_merkle_root).
    let cb_for_utxo = make_coinbase_tx(1, max_subsidy, 0x33);
    let cb_for_utxo_id = cb_for_utxo.id();
    let missing_outpoint = TransactionOutpoint::new(Hash::from_u64_word(0xfeed_face), 0);
    let bad_spend = Transaction::new(
        TX_VERSION,
        vec![TransactionInput::new(missing_outpoint, vec![], 0, 0)],
        vec![jio_consensus_core::tx::TransactionOutput::new(
            1_000,
            jio_consensus_core::tx::script_public_key::ScriptPublicKey::new(0, vec![0x44; 34]),
        )],
        0,
        SubnetworkId::NATIVE,
        0,
        vec![],
    );
    let bad_spend_id = bad_spend.id();
    let bad_utxo = build_block_with_parents(
        &engine,
        vec![genesis],
        genesis_ts + 4_000,
        vec![cb_for_utxo, bad_spend],
    );
    let bad_utxo_hash = bad_utxo.header.hash;
    assert_eq!(
        engine.submit_block(&bad_utxo),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidAcceptedIdMerkleRoot {
                got: calc_merkle_root(&[cb_for_utxo_id, bad_spend_id]),
                expected: calc_merkle_root(&[cb_for_utxo_id]),
            }
        )))
    );
    assert_block_completely_absent(&engine, genesis, bad_utxo_hash);
    assert!(
        !jio_consensus_core::utxo::utxo_view::UtxoView::has_utxo(
            engine.utxo_set(),
            &TransactionOutpoint::new(cb_for_utxo_id, 0),
        ),
        "rejected block coinbase must not enter global UTXO set"
    );

    // Tips, virtual state, and QuHash commitment remain completely untouched.
    assert_eq!(engine.dag_tips().expect("tips"), tips_before);
    assert_eq!(engine.virtual_state().expect("vs").expect("present"), vs_before);

    // A valid block submitted afterward succeeds cleanly (proving zero poisoned state).
    let valid_cb = make_coinbase_tx(1, max_subsidy, 0x55);
    let valid_block =
        build_block_with_parents(&engine, vec![genesis], genesis_ts + 5_000, vec![valid_cb]);
    let valid_hash = engine.submit_block(&valid_block).expect("valid block accepted");
    assert_eq!(engine.dag_tips().expect("tips"), vec![valid_hash]);
}

#[test]
fn side_chain_block_does_not_mutate_utxo_quhash_or_virtual_metrics() {
    use jio_consensus_core::blockstatus::BlockStatus;
    use jio_consensus_core::tx::TransactionOutpoint;
    use jio_consensus_core::utxo::utxo_view::UtxoView;

    let engine = init_test_consensus();
    let genesis = engine.params().genesis.hash;
    let genesis_ts = engine.params().genesis.timestamp;
    let subsidy = engine.calc_block_subsidy(1);

    // Build higher-work main chain: genesis -> m1 -> m2.
    let m1_cb = make_coinbase_tx(1, subsidy, 0xa1);
    let m1 = build_block_with_parents(&engine, vec![genesis], genesis_ts + 1_000, vec![m1_cb.clone()]);
    let m1_hash = engine.submit_block(&m1).expect("m1 accepted");

    let m2_cb = make_coinbase_tx(2, engine.calc_block_subsidy(2), 0xa2);
    let m2 = build_block_with_parents(&engine, vec![m1_hash], genesis_ts + 2_000, vec![m2_cb.clone()]);
    let m2_hash = engine.submit_block(&m2).expect("m2 accepted");

    let vs_before = engine.virtual_state().expect("vs").expect("vs present");
    assert_eq!(vs_before.ghostdag_data.selected_parent, m2_hash);
    assert_eq!(vs_before.daa_score, 2);

    // Build lower-work side-chain block branching from genesis with distinct timestamp.
    let s1_cb = make_coinbase_tx(1, subsidy, 0xb1);
    let s1 = build_block_with_parents(&engine, vec![genesis], genesis_ts + 20_000, vec![s1_cb.clone()]);
    let s1_hash = engine.submit_block(&s1).expect("s1 accepted");

    assert_eq!(engine.has_block(&s1_hash), Ok(true));
    assert_eq!(
        engine.get_block_status(s1_hash),
        Ok(Some(BlockStatus::StatusUTXOValid))
    );

    let s1_outpoint = TransactionOutpoint::new(s1_cb.id(), 0);
    let m1_outpoint = TransactionOutpoint::new(m1_cb.id(), 0);
    let m2_outpoint = TransactionOutpoint::new(m2_cb.id(), 0);
    assert!(
        !engine.utxo_set().has_utxo(&s1_outpoint),
        "side-chain coinbase must not enter global UTXO set"
    );
    assert!(engine.utxo_set().has_utxo(&m1_outpoint));
    assert!(engine.utxo_set().has_utxo(&m2_outpoint));

    let vs_after = engine.virtual_state().expect("vs").expect("vs present");
    assert_eq!(vs_after.utxo_commitment, vs_before.utxo_commitment);
    assert_eq!(engine.utxo_commitment(&s1_hash), Ok(None));
    assert_eq!(vs_after.daa_score, vs_before.daa_score);
    assert_eq!(vs_after.bits, vs_before.bits);
    assert_eq!(vs_after.past_median_time, vs_before.past_median_time);
    assert_eq!(vs_after.ghostdag_data.selected_parent, m2_hash);
    assert!(vs_after.parents.contains(&m2_hash) && vs_after.parents.contains(&s1_hash));
}

#[test]
fn rejects_invalid_header_fields_and_timestamp_bounds() {
    let engine = init_test_consensus();
    let genesis = engine.params().genesis.hash;
    let genesis_ts = engine.params().genesis.timestamp;
    let scratchpad = engine
        .epoch_scratchpad(engine.epoch_seed())
        .expect("epoch scratchpad");
    let subsidy = engine.calc_block_subsidy(1);
    let cb = make_coinbase_tx(1, subsidy, 0xc1);
    let base = build_block_with_parents(&engine, vec![genesis], genesis_ts + 1_000, vec![cb.clone()]);

    let resign = |mut header: Header| {
        header = mine_header(Arc::clone(&scratchpad), header);
        Block::new(header, vec![cb.clone()])
    };

    // Invalid blue_score.
    let mut h = base.header.clone();
    h.blue_score = 99;
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidBlueScore {
                got: 99,
                expected: 1,
            }
        )))
    );

    // Invalid blue_work.
    let mut h = base.header.clone();
    h.blue_work = 0.into();
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidBlueWork
        )))
    );

    // Invalid daa_score.
    let mut h = base.header.clone();
    h.daa_score = 42;
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidDaaScore {
                got: 42,
                expected: 1,
            }
        )))
    );

    // Invalid bits (still valid PoW under slightly tighter or easier target).
    let mut h = base.header.clone();
    let wrong_bits = 0x207f_fffe;
    h.bits = wrong_bits;
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidBits {
                got: wrong_bits,
                expected: TEST_BITS,
            }
        )))
    );

    // TimestampTooEarly (< genesis past_median_time).
    let mut h = base.header.clone();
    h.timestamp = genesis_ts.saturating_sub(1);
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::TimestampTooEarly {
                timestamp: genesis_ts.saturating_sub(1),
                past_median_time: genesis_ts,
            }
        )))
    );

    // TimestampTooFarInFuture (exceeds wall-clock + tolerance).
    let mut h = base.header.clone();
    h.timestamp = u64::MAX / 2;
    assert!(matches!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::TimestampTooFarInFuture { .. }
        )))
    ));

    // Invalid pruning_point.
    let mut h = base.header.clone();
    let bad_pp = Hash::from_u64_word(0x1234_5678);
    h.pruning_point = bad_pp;
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidPruningPoint {
                got: bad_pp,
                expected: genesis,
            }
        )))
    );

    // Invalid utxo_commitment.
    let mut h = base.header.clone();
    let bad_commit = Hash::from_u64_word(0x8765_4321);
    let expected_commit = h.utxo_commitment;
    h.utxo_commitment = bad_commit;
    assert_eq!(
        engine.submit_block(&resign(h)),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::InvalidUtxoCommitment {
                got: bad_commit,
                expected: expected_commit,
            }
        )))
    );
}

#[test]
fn rejects_mergeset_too_large_and_depth_violations() {
    // MergesetTooLarge with mergeset_size_limit = 1.
    let engine_ms = init_custom_test_consensus(|p| {
        p.mergeset_size_limit = 1;
    });
    let genesis = engine_ms.params().genesis.hash;
    let g_ts = engine_ms.params().genesis.timestamp;
    let subsidy = engine_ms.calc_block_subsidy(1);
    let a = build_block_with_parents(
        &engine_ms,
        vec![genesis],
        g_ts + 1_000,
        vec![make_coinbase_tx(1, subsidy, 0xd1)],
    );
    let a_hash = engine_ms.submit_block(&a).expect("a accepted");
    let b = build_block_with_parents(
        &engine_ms,
        vec![genesis],
        g_ts + 1_001,
        vec![make_coinbase_tx(1, subsidy, 0xd2)],
    );
    let b_hash = engine_ms.submit_block(&b).expect("b accepted");

    let merge_ab = build_block_with_parents(
        &engine_ms,
        vec![a_hash, b_hash],
        g_ts + 2_000,
        vec![make_coinbase_tx(2, subsidy, 0xd3)],
    );
    assert_eq!(
        engine_ms.submit_block(&merge_ab),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::MergesetTooLarge { actual: 2, max: 1 }
        )))
    );
    assert_block_completely_absent(&engine_ms, a_hash, merge_ab.header.hash);

    // MergeDepthViolation and FinalityViolation with small depths (merge=2, finality=4, pruning=6).
    let engine_depth = init_custom_test_consensus(|p| {
        p.merge_depth = 2;
        p.finality_depth = 4;
        p.pruning_depth = 6;
    });
    let d_genesis = engine_depth.params().genesis.hash;
    let d_ts = engine_depth.params().genesis.timestamp;
    let d_subsidy = engine_depth.calc_block_subsidy(1);

    let side = build_block_with_parents(
        &engine_depth,
        vec![d_genesis],
        d_ts + 500,
        vec![make_coinbase_tx(1, d_subsidy, 0xe0)],
    );
    let side_hash = engine_depth.submit_block(&side).expect("side accepted");

    let mut tip = d_genesis;
    for i in 1_u64..=3 {
        let blk = build_block_with_parents(
            &engine_depth,
            vec![tip],
            d_ts + i * 1_000,
            vec![make_coinbase_tx(i, d_subsidy, 0xe0 + i as u8)],
        );
        tip = engine_depth.submit_block(&blk).expect("chain block accepted");
    }

    // At sp daa_score = 3 (> merge_depth=2, <= finality_depth=4), merging `side` violates merge_depth.
    let merge_violation = build_block_with_parents(
        &engine_depth,
        vec![tip, side_hash],
        d_ts + 4_000,
        vec![make_coinbase_tx(4, d_subsidy, 0xee)],
    );
    assert_eq!(
        engine_depth.submit_block(&merge_violation),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::MergeDepthViolation(side_hash)
        )))
    );
    assert_block_completely_absent(&engine_depth, tip, merge_violation.header.hash);

    // Advance main chain to daa_score = 5 (> finality_depth=4): merging `side` violates finality_depth.
    for i in 4_u64..=5 {
        let blk = build_block_with_parents(
            &engine_depth,
            vec![tip],
            d_ts + i * 1_000,
            vec![make_coinbase_tx(i, d_subsidy, 0xe0 + i as u8)],
        );
        tip = engine_depth.submit_block(&blk).expect("chain block accepted");
    }
    let finality_violation = build_block_with_parents(
        &engine_depth,
        vec![tip, side_hash],
        d_ts + 6_000,
        vec![make_coinbase_tx(6, d_subsidy, 0xef)],
    );
    assert_eq!(
        engine_depth.submit_block(&finality_violation),
        Err(ConsensusError::Core(ConsensusCoreError::Block(
            BlockError::FinalityViolation(side_hash)
        )))
    );
    assert_block_completely_absent(&engine_depth, tip, finality_violation.header.hash);
}
