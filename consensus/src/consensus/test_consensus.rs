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
    let mut header = test_header(vec![genesis], TEST_BITS, 0);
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
    // Header keeps ZERO hash_merkle_root despite carrying a non-empty transaction body.
    let mut bad_merkle_base = test_header(vec![genesis], TEST_BITS, 0);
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
