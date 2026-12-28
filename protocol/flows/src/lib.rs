//! P2P protocol flows (v5/v6) for `rusty-jio`.

pub mod flow_context;
pub mod flow_trait;
pub mod flowcontext;
pub mod v5;
pub mod v6;

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::{Arc, RwLock};

    use jio_addressmanager::AddressManager;
    use jio_consensus::consensus::ConsensusEngine;
    use jio_consensus_core::config::params::Params;
    use jio_consensus_core::network::{NetworkId, NetworkType};
    use jio_consensusmanager::ConsensusManager;
    use jio_database::MemoryStore;
    use jio_mining::mempool::Mempool;
    use jio_p2p::core::P2pMessage;
    use jio_p2p::core::hub::Hub;

    use crate::flow_context::FlowContext;
    use crate::flow_trait::Flow;
    use crate::v6::V6FlowRouter;

    #[test]
    fn v6_flow_handles_ping_and_pruning_anticone() {
        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, addr_mgr, hub));

        let peer: SocketAddr = "127.0.0.1:16111".parse().unwrap();
        let router = V6FlowRouter::new(ctx, peer);

        let pong = router
            .handle_message(P2pMessage::Ping { nonce: 99 })
            .unwrap();
        assert!(matches!(pong.as_slice(), [P2pMessage::Pong { nonce: 99 }]));

        let pp = router
            .handle_message(P2pMessage::RequestPruningPointAndAnticone {
                pruning_point: genesis,
            })
            .unwrap();
        assert!(matches!(
            pp.as_slice(),
            [P2pMessage::PruningPointAndAnticone { pruning_point, anticone }]
                if *pruning_point == genesis && anticone == &[genesis]
        ));
    }

    #[test]
    fn peer_scorer_maps_consensus_errors_and_bans() {
        use jio_consensus::errors::ConsensusError;
        use jio_consensus_core::errors::consensus::ConsensusCoreError;
        use jio_hashes::Hash;
        use jio_p2p::core::peer::{PENALTY_INVALID_HEADER, PENALTY_INVALID_POW, PENALTY_NONE};

        use crate::v5::consensus_error_penalty;

        assert_eq!(
            consensus_error_penalty(&ConsensusError::MissingParent(Hash::ZERO)).0,
            PENALTY_NONE
        );
        assert_eq!(
            consensus_error_penalty(&ConsensusError::DuplicateBlock(Hash::ZERO)).0,
            PENALTY_NONE
        );
        assert_eq!(
            consensus_error_penalty(&ConsensusError::InvalidPow).0,
            PENALTY_INVALID_POW
        );
        assert_eq!(
            consensus_error_penalty(&ConsensusError::Core(ConsensusCoreError::InvalidHeaderHash)).0,
            PENALTY_INVALID_HEADER
        );

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, Arc::clone(&addr_mgr), hub));

        let peer: SocketAddr = "127.0.0.9:16111".parse().unwrap();
        let outcome = ctx.penalize_peer(peer, PENALTY_INVALID_POW, "invalid pow");
        assert!(outcome.should_ban);
        assert!(addr_mgr.is_banned(peer.ip()).unwrap());
    }

    #[test]
    fn invalid_transaction_is_rejected_and_not_relayed() {
        use jio_consensus_core::constants::TX_VERSION;
        use jio_consensus_core::subnets::SubnetworkId;
        use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
        use jio_consensus_core::tx::{
            Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
        };
        use jio_hashes::Hash;
        use jio_p2p::common::ProtocolVersion;
        use jio_p2p::core::peer::Peer;

        use crate::v5::V5FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let observer: SocketAddr = "127.0.0.2:16111".parse().unwrap();
        let observer_rx = hub
            .register_peer(Peer::new(observer, ProtocolVersion::V6, "obs", false, 1))
            .unwrap();
        let ctx = Arc::new(FlowContext::new(cm, Arc::clone(&mempool), addr_mgr, hub));

        let sender: SocketAddr = "127.0.0.3:16111".parse().unwrap();
        let router = V5FlowRouter::new(ctx, sender);
        let forged_tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(999), 0),
                Vec::new(),
                0,
                1,
            )],
            vec![TransactionOutput::new(
                10_000,
                ScriptPublicKey::new(0, vec![0xaa; 34]),
            )],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );

        let replies = router
            .handle_message(P2pMessage::Transaction(forged_tx))
            .unwrap();
        assert!(replies.is_empty());
        assert!(mempool.read().unwrap().is_empty());
        assert!(observer_rx.try_recv().is_err());
    }

    #[test]
    fn legacy_pruning_point_utxo_chunk_does_not_ban_peer() {
        use jio_consensus_core::quhash::QuHashSnapshot;
        use jio_hashes::Hash;

        use crate::v5::V5FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, Arc::clone(&addr_mgr), hub));

        let peer: SocketAddr = "127.0.0.4:16111".parse().unwrap();
        let router = V5FlowRouter::new(Arc::clone(&ctx), peer);
        let legacy_chunk = P2pMessage::PruningPointUtxoChunk {
            snapshot: Some(QuHashSnapshot {
                head_hash: Hash::from_u64_word(123),
                head_seq: 1,
                slots: Vec::new(),
            }),
            is_final: true,
        };

        for _ in 0..5 {
            assert!(
                router
                    .handle_message(legacy_chunk.clone())
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(ctx.peer_scorer.score(peer), 0);
        assert!(!addr_mgr.is_banned(peer.ip()).unwrap());
    }

    #[test]
    fn compact_block_full_hit_partial_hit_and_collision_safety() {
        use jio_consensus_core::block::Block;
        use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
        use jio_consensus_core::header::Header;
        use jio_consensus_core::subnets::SubnetworkId;
        use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
        use jio_consensus_core::tx::{
            Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
        };
        use jio_hashes::Hash;
        use jio_p2p::core::compact::{
            CompactReconstruction, build_compact_block, compute_short_tx_id,
            reconstruct_compact_block, reconstruct_compact_block_with_txns, short_tx_id_key,
        };

        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let coinbase = Transaction::new(
            TX_VERSION,
            Vec::new(),
            vec![TransactionOutput::new(50_000, spk.clone())],
            0,
            SubnetworkId::COINBASE,
            0,
            b"cb".to_vec(),
        );
        // Simulate PQ signatures (~5.5 KB per tx) across 10 transactions.
        let pq_txs: Vec<Transaction> = (1u64..=10)
            .map(|i| {
                Transaction::new(
                    TX_VERSION,
                    vec![TransactionInput::new(
                        TransactionOutpoint::new(Hash::from_u64_word(i), 0),
                        vec![0x42; 5_500],
                        0,
                        1,
                    )],
                    vec![TransactionOutput::new(10_000, spk.clone())],
                    0,
                    SubnetworkId::NATIVE,
                    0,
                    Vec::new(),
                )
            })
            .collect();

        let mut all_txs = Vec::with_capacity(1 + pq_txs.len());
        all_txs.push(coinbase);
        all_txs.extend(pq_txs.clone());
        let merkle_root = jio_consensus_core::merkle::calc_hash_merkle_root(all_txs.iter(), false);
        let header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::from_u64_word(1)]],
            merkle_root,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            1,
            1.into(),
            1,
            Hash::ZERO,
        );
        let full_block = Block::new(header, all_txs);
        assert!(full_block.verify_merkle_root());

        let nonce = 0x1234_5678_9abc_def0;
        let compact = build_compact_block(&full_block, nonce);

        // Measure exact framed wire sizes (full PQ block vs compact block).
        let mut full_wire = Vec::new();
        jio_p2p::core::write_frame(&mut full_wire, &P2pMessage::Block(full_block.clone())).unwrap();
        let mut compact_wire = Vec::new();
        jio_p2p::core::write_frame(
            &mut compact_wire,
            &P2pMessage::CompactBlock(compact.clone()),
        )
        .unwrap();
        let full_wire_bytes = full_wire.len();
        let compact_wire_bytes = compact_wire.len();
        println!(
            "compact_block_wire_bytes={compact_wire_bytes} full_block_wire_bytes={full_wire_bytes} reduction={:.2}%",
            (1.0 - (compact_wire_bytes as f64 / full_wire_bytes as f64)) * 100.0
        );
        assert!(
            compact_wire_bytes * 20 < full_wire_bytes,
            "expected >95% reduction: full={full_wire_bytes} bytes, compact={compact_wire_bytes} bytes"
        );

        // (1) Full mempool hit reconstructs exact Block with 0 missing fetches.
        let full_pool: Vec<(Hash, Transaction)> = pq_txs
            .iter()
            .cloned()
            .map(|tx| (jio_consensus_core::hashing::tx::id(&tx), tx))
            .collect();
        let reconstructed = reconstruct_compact_block(&compact, full_pool.clone()).unwrap();
        assert_eq!(reconstructed, full_block);

        // (2) Partial mempool hit returns exact missing indexes & reconstructs after delta fetch.
        let partial_pool: Vec<(Hash, Transaction)> = full_pool
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != 2 && *idx != 7)
            .map(|(_, item)| item.clone())
            .collect();
        let missing = reconstruct_compact_block(&compact, partial_pool.clone()).unwrap_err();
        assert_eq!(missing, vec![3, 8]); // +1 for prefilled coinbase at index 0
        let fetched = vec![
            full_block.transactions[3].clone(),
            full_block.transactions[8].clone(),
        ];
        match reconstruct_compact_block_with_txns(&compact, partial_pool, &missing, &fetched) {
            CompactReconstruction::Complete(blk) => assert_eq!(*blk, full_block),
            other => panic!("expected Complete reconstruction, got {other:?}"),
        }

        // (3) Duplicate/colliding short IDs fall back safely to missing instead of substituting wrong tx.
        let mut colliding_compact = compact.clone();
        let dup_sid = compute_short_tx_id(
            &short_tx_id_key(full_block.header.hash, nonce),
            &jio_consensus_core::hashing::tx::id(&pq_txs[0]),
        );
        colliding_compact.short_ids[0] = dup_sid;
        colliding_compact.short_ids[1] = dup_sid;
        let colliding_missing =
            reconstruct_compact_block(&colliding_compact, full_pool).unwrap_err();
        assert_eq!(colliding_missing, vec![1, 2]);
    }

    #[test]
    fn compact_block_rejects_bad_hash_and_invalid_pow_before_mempool_snapshot() {
        use jio_consensus_core::constants::BLOCK_VERSION;
        use jio_consensus_core::header::Header;
        use jio_hashes::Hash;
        use jio_p2p::core::compact::CompactBlock;
        use jio_p2p::core::peer::{PENALTY_INVALID_HEADER, PENALTY_INVALID_POW};

        use crate::v5::V5FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, Arc::clone(&addr_mgr), hub));

        // (1) Bad cached header hash -> PENALTY_INVALID_HEADER & PeerMisbehaving.
        let peer_bad_hash: SocketAddr = "127.0.0.10:16111".parse().unwrap();
        let router1 = V5FlowRouter::new(Arc::clone(&ctx), peer_bad_hash);
        let mut bad_hash_header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::from_u64_word(1)]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x1d00_ffff, // valid hard target so check_pow runs and returns InvalidPow
            0,
            1,
            1.into(),
            1,
            Hash::ZERO,
        );
        bad_hash_header.hash = Hash::from_u64_word(999_999);
        let err = router1
            .handle_message(P2pMessage::CompactBlock(CompactBlock {
                header: bad_hash_header,
                nonce: 1,
                short_ids: Vec::new(),
                prefilled_txs: Vec::new(),
            }))
            .unwrap_err();
        assert!(matches!(
            err,
            jio_p2p::common::P2pError::PeerMisbehaving { score, .. } if score >= PENALTY_INVALID_HEADER
        ));
        assert!(addr_mgr.is_banned(peer_bad_hash.ip()).unwrap());

        // (2) Valid hash, invalid PoW -> PENALTY_INVALID_POW & PeerMisbehaving.
        let peer_bad_pow: SocketAddr = "127.0.0.11:16111".parse().unwrap();
        let router2 = V5FlowRouter::new(Arc::clone(&ctx), peer_bad_pow);
        let valid_hash_bad_pow = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::from_u64_word(1)]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x1d00_ffff, // valid hard target so check_pow fails with InvalidPow
            0,
            1,
            1.into(),
            1,
            Hash::ZERO,
        );
        let err = router2
            .handle_message(P2pMessage::CompactBlock(CompactBlock {
                header: valid_hash_bad_pow,
                nonce: 2,
                short_ids: Vec::new(),
                prefilled_txs: Vec::new(),
            }))
            .unwrap_err();
        assert!(matches!(
            err,
            jio_p2p::common::P2pError::PeerMisbehaving { score, .. } if score >= PENALTY_INVALID_POW
        ));
        assert!(addr_mgr.is_banned(peer_bad_pow.ip()).unwrap());
    }

    #[test]
    fn request_compact_block_txns_deduplicates_missing_indexes() {
        use jio_p2p::core::compact::RequestCompactBlockTxns;

        use crate::v5::V5FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let genesis_tx_count = engine
            .get_block(genesis)
            .unwrap()
            .unwrap()
            .transactions
            .len();
        assert!(genesis_tx_count >= 1);
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, addr_mgr, hub));

        let peer: SocketAddr = "127.0.0.12:16111".parse().unwrap();
        let router = V5FlowRouter::new(ctx, peer);
        let replies = router
            .handle_message(P2pMessage::RequestCompactBlockTxns(
                RequestCompactBlockTxns {
                    block_hash: genesis,
                    missing_indexes: vec![0, 0, 0, 0, 0],
                },
            ))
            .unwrap();
        assert!(matches!(
            replies.as_slice(),
            [P2pMessage::CompactBlockTxns(resp)] if resp.txs.len() == 1 && resp.block_hash == genesis
        ));
    }

    #[test]
    fn oversized_tx_payload_is_rejected_by_bounds_check() {
        use jio_consensus_core::constants::TX_VERSION;
        use jio_consensus_core::subnets::SubnetworkId;
        use jio_consensus_core::tx::Transaction;
        use jio_p2p::common::{MAX_TX_PAYLOAD_BYTES, P2pError};
        use jio_p2p::core::validate_message_bounds;

        let tx = Transaction::new(
            TX_VERSION,
            Vec::new(),
            Vec::new(),
            0,
            SubnetworkId::NATIVE,
            0,
            vec![0xaa; MAX_TX_PAYLOAD_BYTES + 1],
        );
        assert!(matches!(
            validate_message_bounds(&P2pMessage::Transaction(tx)),
            Err(P2pError::MessageBoundExceeded {
                field: "tx.payload",
                ..
            })
        ));
    }

    #[test]
    fn request_headers_and_headers_validation() {
        use jio_consensus_core::constants::BLOCK_VERSION;
        use jio_consensus_core::header::Header;
        use jio_hashes::Hash;
        use jio_p2p::common::P2pError;
        use jio_p2p::core::peer::PENALTY_INVALID_POW;

        use crate::v5::V5FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, Arc::clone(&addr_mgr), hub));

        let peer: SocketAddr = "127.0.0.20:16111".parse().unwrap();
        let router = V5FlowRouter::new(Arc::clone(&ctx), peer);

        // RequestHeaders for genesis returns bounded Headers containing genesis.
        let replies = router
            .handle_message(P2pMessage::RequestHeaders {
                low_hash: Hash::ZERO,
                high_hash: genesis,
            })
            .unwrap();
        assert!(matches!(
            replies.as_slice(),
            [P2pMessage::Headers(headers)] if headers.len() == 1 && headers[0].hash == genesis
        ));

        // Incoming Header with invalid PoW is penalized & triggers ban.
        let bad_pow_header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![genesis]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x1d00_ffff,
            0,
            1,
            1.into(),
            1,
            Hash::ZERO,
        );
        let err = router
            .handle_message(P2pMessage::Headers(vec![bad_pow_header]))
            .unwrap_err();
        assert!(matches!(
            err,
            P2pError::PeerMisbehaving { score, .. } if score >= PENALTY_INVALID_POW
        ));
        assert!(addr_mgr.is_banned(peer.ip()).unwrap());
    }

    #[test]
    fn in_flight_dedup_suppresses_duplicate_block_and_tx_requests() {
        use jio_hashes::Hash;

        use crate::v5::V5FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, addr_mgr, hub));

        let peer: SocketAddr = "127.0.0.21:16111".parse().unwrap();
        let router = V5FlowRouter::new(ctx, peer);

        // First InvRelayBlock triggers RequestBlock; second is deduplicated.
        let blk_hash = Hash::from_u64_word(555);
        assert!(matches!(
            router
                .handle_message(P2pMessage::InvRelayBlock { hash: blk_hash })
                .unwrap()
                .as_slice(),
            [P2pMessage::RequestBlock { hash }] if *hash == blk_hash
        ));
        assert!(
            router
                .handle_message(P2pMessage::InvRelayBlock { hash: blk_hash })
                .unwrap()
                .is_empty()
        );

        // First InvTransactions triggers RequestTransactions; second suppresses duplicate IDs.
        let tx1 = Hash::from_u64_word(11);
        let tx2 = Hash::from_u64_word(22);
        let tx3 = Hash::from_u64_word(33);
        assert!(matches!(
            router
                .handle_message(P2pMessage::InvTransactions { ids: vec![tx1, tx2] })
                .unwrap()
                .as_slice(),
            [P2pMessage::RequestTransactions { ids }] if ids == &[tx1, tx2]
        ));
        assert!(matches!(
            router
                .handle_message(P2pMessage::InvTransactions { ids: vec![tx1, tx2, tx3] })
                .unwrap()
                .as_slice(),
            [P2pMessage::RequestTransactions { ids }] if ids == &[tx3]
        ));
    }

    #[test]
    fn hub_broadcast_encodes_once_into_arc_bytes() {
        use jio_hashes::Hash;
        use jio_p2p::common::ProtocolVersion;
        use jio_p2p::core::hub::HubFrame;
        use jio_p2p::core::peer::Peer;
        use std::sync::Arc;

        let hub = Hub::new(16);
        let p1: SocketAddr = "127.0.0.30:16111".parse().unwrap();
        let p2: SocketAddr = "127.0.0.31:16111".parse().unwrap();
        let (_, rx1) = hub
            .register_peer_frames(Peer::new(p1, ProtocolVersion::V6, "p1", false, 1))
            .unwrap();
        let (_, rx2) = hub
            .register_peer_frames(Peer::new(p2, ProtocolVersion::V6, "p2", false, 1))
            .unwrap();

        let sent = hub.broadcast(
            &P2pMessage::InvRelayBlock {
                hash: Hash::from_u64_word(42),
            },
            None,
        );
        assert_eq!(sent, 2);

        let f1 = rx1.try_recv().unwrap();
        let f2 = rx2.try_recv().unwrap();
        match (f1, f2) {
            (HubFrame::Encoded(b1), HubFrame::Encoded(b2)) => {
                assert!(Arc::ptr_eq(&b1, &b2));
            }
            other => panic!("expected Encoded Arc<[u8]> frames, got {other:?}"),
        }
    }

    #[test]
    fn orphan_pool_enforces_byte_cap_and_per_peer_quota() {
        use jio_consensus_core::block::Block;
        use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
        use jio_consensus_core::header::Header;
        use jio_consensus_core::subnets::SubnetworkId;
        use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
        use jio_consensus_core::tx::{
            Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
        };
        use jio_hashes::Hash;

        use crate::flowcontext::orphans::{OrphanBlockPool, estimate_block_bytes};

        let make_orphan = |id: u64, parents: Vec<Hash>, sig_bytes: usize| -> Block {
            let tx = Transaction::new(
                TX_VERSION,
                vec![TransactionInput::new(
                    TransactionOutpoint::new(Hash::from_u64_word(id), 0),
                    vec![0x11; sig_bytes],
                    0,
                    1,
                )],
                vec![TransactionOutput::new(
                    1_000,
                    ScriptPublicKey::new(0, vec![0xaa; 34]),
                )],
                0,
                SubnetworkId::NATIVE,
                0,
                Vec::new(),
            );
            let header = Header::new_finalized(
                BLOCK_VERSION,
                vec![parents],
                Hash::from_u64_word(id),
                Hash::ZERO,
                Hash::ZERO,
                1_700_000_000_000 + id,
                0x207f_ffff,
                0,
                id,
                1.into(),
                id,
                Hash::ZERO,
            );
            Block::new(header, vec![tx])
        };

        let b1 = make_orphan(1, vec![Hash::from_u64_word(100)], 256);
        let blk_size = estimate_block_bytes(&b1);
        let peer_a: SocketAddr = "127.0.0.40:16111".parse().unwrap();
        let peer_b: SocketAddr = "127.0.0.41:16111".parse().unwrap();

        // Enforce per-peer quota = 2 and byte cap = 3 * blk_size.
        let mut pool = OrphanBlockPool::with_limits(16, blk_size * 3, 2);
        let b2 = make_orphan(2, vec![Hash::from_u64_word(100)], 256);
        let b3 = make_orphan(3, vec![Hash::from_u64_word(100)], 256);
        let b4 = make_orphan(4, vec![Hash::from_u64_word(100)], 256);
        let b5 = make_orphan(5, vec![Hash::from_u64_word(100)], 256);

        assert!(pool.insert_from_peer(peer_a, b1));
        assert!(pool.insert_from_peer(peer_a, b2));
        // Third orphan from peer_a evicts peer_a's oldest (b1), keeping peer_a at quota 2.
        assert!(pool.insert_from_peer(peer_a, b3));
        assert_eq!(pool.peer_count(&peer_a), 2);
        assert_eq!(pool.len(), 2);

        // peer_b adds b4 (total 3 = byte cap), then b5 evicts oldest (b2 from peer_a).
        assert!(pool.insert_from_peer(peer_b, b4));
        assert_eq!(pool.total_bytes(), blk_size * 3);
        assert!(pool.insert_from_peer(peer_b, b5));
        assert!(pool.total_bytes() <= blk_size * 3);
        assert_eq!(pool.peer_count(&peer_a), 1);
        assert_eq!(pool.peer_count(&peer_b), 2);

        // Oversized single block exceeding max_bytes is rejected immediately.
        let huge = make_orphan(99, vec![Hash::from_u64_word(100)], blk_size * 4);
        assert!(!pool.insert_from_peer(peer_b, huge));
    }

    #[test]
    fn orphan_pool_take_children_cleans_stale_by_parent_and_bytes() {
        use jio_consensus_core::block::Block;
        use jio_consensus_core::constants::BLOCK_VERSION;
        use jio_consensus_core::header::Header;
        use jio_hashes::Hash;

        use crate::flowcontext::orphans::OrphanBlockPool;

        let p1 = Hash::from_u64_word(10);
        let p2 = Hash::from_u64_word(20);
        let header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![p1, p2]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            1,
            1.into(),
            1,
            Hash::ZERO,
        );
        let child = Block::new(header, Vec::new());
        let peer: SocketAddr = "127.0.0.42:16111".parse().unwrap();

        let mut pool = OrphanBlockPool::new(16);
        assert!(pool.insert_from_peer(peer, child.clone()));
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.by_parent_len(), 2);
        assert!(pool.total_bytes() > 0);
        assert_eq!(pool.peer_count(&peer), 1);

        // Taking children of p1 must also clear p2's stale by_parent entry, bytes, and peer count.
        let taken = pool.take_children(&p1);
        assert_eq!(taken, vec![child]);
        assert!(pool.is_empty());
        assert_eq!(pool.by_parent_len(), 0);
        assert_eq!(pool.total_bytes(), 0);
        assert_eq!(pool.peer_count(&peer), 0);
    }

    #[test]
    fn exponential_locator_spacing_cap_and_cycle_guard() {
        use jio_hashes::Hash;
        use jio_p2p::common::MAX_BLOCK_LOCATOR_HASHES;

        use crate::v5::ibd::build_exponential_locator;

        // Linear chain of 100 blocks: 100 -> 99 -> ... -> 1 -> None.
        let loc = build_exponential_locator(Hash::from_u64_word(100), 64, |h| {
            let n = h.to_le_u64()[3];
            (n > 1).then(|| Hash::from_u64_word(n - 1))
        });
        let heights: Vec<u64> = loc.iter().map(|h| h.to_le_u64()[3]).collect();
        // First 10 entries are step=1: 100..=91, then steps double (2, 4, 8, 16, 32...) ending at 1.
        assert_eq!(&heights[..10], &[100, 99, 98, 97, 96, 95, 94, 93, 92, 91]);
        assert_eq!(heights[10], 89); // step 2
        assert_eq!(heights[11], 85); // step 4
        assert_eq!(heights[12], 77); // step 8
        assert_eq!(heights[13], 61); // step 16
        assert_eq!(heights[14], 29); // step 32
        assert_eq!(*heights.last().unwrap(), 1);
        assert!(heights.len() <= MAX_BLOCK_LOCATOR_HASHES);

        // Strict cap test: exponential locator over 500k blocks fits in ~28 entries (<< 128),
        // and explicit small limit is respected exactly.
        let capped = build_exponential_locator(
            Hash::from_u64_word(500_000),
            MAX_BLOCK_LOCATOR_HASHES + 50,
            |h| {
                let n = h.to_le_u64()[3];
                (n > 1).then(|| Hash::from_u64_word(n - 1))
            },
        );
        assert!(capped.len() <= MAX_BLOCK_LOCATOR_HASHES);
        assert_eq!(*capped.last().unwrap(), Hash::from_u64_word(1));

        let small_limit = build_exponential_locator(Hash::from_u64_word(100), 5, |h| {
            let n = h.to_le_u64()[3];
            (n > 1).then(|| Hash::from_u64_word(n - 1))
        });
        assert_eq!(small_limit.len(), 5);

        // Cycle guard test: A -> B -> A must terminate cleanly.
        let a = Hash::from_u64_word(1);
        let b = Hash::from_u64_word(2);
        let cyclic = build_exponential_locator(a, 16, |h| if h == a { Some(b) } else { Some(a) });
        assert_eq!(cyclic, vec![a, b]);
    }

    #[test]
    fn v6_pruning_point_anticone_returns_engine_pruning_point() {
        use jio_hashes::Hash;

        use crate::v6::V6FlowRouter;

        let db = Arc::new(MemoryStore::default());
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, addr_mgr, hub));

        let peer: SocketAddr = "127.0.0.43:16111".parse().unwrap();
        let router = V6FlowRouter::new(ctx, peer);

        // Even when peer asks for an arbitrary hash, v6 returns the engine's real pruning point.
        let replies = router
            .handle_message(P2pMessage::RequestPruningPointAndAnticone {
                pruning_point: Hash::from_u64_word(999_999),
            })
            .unwrap();
        assert!(matches!(
            replies.as_slice(),
            [P2pMessage::PruningPointAndAnticone { pruning_point, anticone }]
                if *pruning_point == genesis && anticone == &[genesis]
        ));
    }
}
