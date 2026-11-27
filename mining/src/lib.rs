extern crate jio_consensus as consensus;
extern crate jio_consensus_core as consensus_core;

pub mod block_template;
pub mod errors;
pub mod feerate;
pub mod manager;
pub mod mempool;
pub mod model;

pub use errors::{MiningError, MiningResult};
pub use manager::MiningManager;

#[cfg(test)]
mod tests {
    use super::*;
    use block_template::policy::BASE_BLOCK_SUBSIDY;
    use consensus::consensus::test_consensus::TestConsensus;
    use consensus_core::api::ConsensusApi;
    use consensus_core::block::Block;
    use consensus_core::config::params::default_mainnet_params;
    use consensus_core::sign::{SigHashType, calc_schnorr_signature_hash};
    use consensus_core::subnets::SubnetworkId;
    use consensus_core::tx::{
        ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
    };
    use jio_math::Uint256;
    use jio_pow::check_proof_of_work;
    use jio_txscript::script_builder::ScriptBuilder;
    use mempool::{InsertionResult, MempoolConfig};
    use secp256k1::{Keypair, Secp256k1};
    use std::sync::Arc;

    struct TestEnv {
        _test_consensus: TestConsensus,
        handles: Vec<std::thread::JoinHandle<()>>,
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let handles = std::mem::take(&mut self.handles);
            self._test_consensus.shutdown(handles);
        }
    }

    fn setup_test_mining_manager() -> (MiningManager, TestEnv, Keypair) {
        let mut params = default_mainnet_params();
        params.genesis.header.bits = 0x207fffff; // Easy PoW for tests
        let config = consensus::config::ConfigBuilder::new(params).build();

        let test_consensus = TestConsensus::create_from_temp_db_and_dummy_sender(&config);
        let handles = test_consensus.init();

        let secp = Secp256k1::new();
        let keypair = Keypair::new(&secp, &mut rand::thread_rng());

        let mempool_config = MempoolConfig {
            maximum_transaction_count: 1000,
            maximum_transaction_mass: 500_000,
            minimum_relay_transaction_fee: 100,
            orphan_pool_size_limit: 100,
            accept_non_standard: true,
        };

        let manager = MiningManager::new(test_consensus.consensus.clone(), mempool_config);
        let env = TestEnv {
            _test_consensus: test_consensus,
            handles,
        };
        (manager, env, keypair)
    }

    fn mine_block(mut block: Block, target: Uint256) -> Block {
        let mut header = (*block.header).clone();
        for nonce in 0..200_000u64 {
            header.nonce = nonce;
            let pre_pow = header.pre_pow_hash();
            if let Ok(pow_hash) =
                check_proof_of_work(pre_pow, header.timestamp, header.nonce, target)
            {
                header.hash = pow_hash;
                block.header = Arc::new(header);
                return block;
            }
        }
        panic!("failed to mine block with target bits");
    }

    #[test]
    fn test_mining_manager_block_template_and_submission() {
        let (manager, _temp_dir, keypair) = setup_test_mining_manager();

        // 1. Generate Block Template
        let (xonly_pk, _) = keypair.x_only_public_key();
        let miner_spk: ScriptPublicKey =
            jio_txscript::pay_to_pubkey_script(&xonly_pk.serialize()).into();

        let template = manager
            .get_block_template(miner_spk.clone(), vec![1, 2, 3, 4])
            .expect("should generate block template");

        assert_eq!(template.block.transactions.len(), 1); // Coinbase only
        assert_eq!(
            template.block.transactions[0].outputs[0].value,
            BASE_BLOCK_SUBSIDY
        );

        // 2. Solve PoW for template header
        let target = Uint256::from_compact_target_bits(template.block.header.bits);
        let block = mine_block(template.block, target);

        // 3. Submit block to consensus
        let gd = manager
            .submit_block(block.clone())
            .expect("block submission should succeed");
        assert_eq!(gd.blue_score, 1);
        assert_eq!(manager.consensus().get_tips(), vec![block.header.hash]);
    }

    #[test]
    fn test_mempool_tx_lifecycle_and_eviction() {
        let (manager, _temp_dir, keypair) = setup_test_mining_manager();
        let secp = Secp256k1::new();
        let (xonly_pk, _) = keypair.x_only_public_key();
        let miner_spk: ScriptPublicKey =
            jio_txscript::pay_to_pubkey_script(&xonly_pk.serialize()).into();

        // 1. Mine block 1 so miner has a coinbase output
        let template1 = manager
            .get_block_template(miner_spk.clone(), vec![])
            .unwrap();
        let target = Uint256::from_compact_target_bits(template1.block.header.bits);
        let block1 = mine_block(template1.block, target);
        manager.submit_block(block1.clone()).unwrap();

        // 2. Advance DAA score past coinbase maturity (coinbase maturity is 100)
        for _ in 2..=102 {
            let t = manager
                .get_block_template(miner_spk.clone(), vec![])
                .unwrap();
            let b = mine_block(t.block, target);
            manager.submit_block(b).unwrap();
        }

        // 3. Create a transaction spending Block 1's coinbase output
        let cb_outpoint = TransactionOutpoint::new(block1.transactions[0].id(), 0);
        let mut spend_tx = Transaction::new(
            1,
            vec![TransactionInput::new(cb_outpoint, vec![], 0, 1)],
            vec![TransactionOutput::new(
                BASE_BLOCK_SUBSIDY - 10_000,
                miner_spk.clone(),
            )],
            0,
            SubnetworkId::from_bytes([0u8; 20]),
            0,
            vec![],
        );

        // Sign with Schnorr
        let sighash = calc_schnorr_signature_hash(&spend_tx, 0, SigHashType::ALL);
        let msg = secp256k1::Message::from_digest_slice(&sighash.as_bytes()).unwrap();
        let sig = secp.sign_schnorr(&msg, &keypair);
        spend_tx.inputs[0].signature_script = ScriptBuilder::new().add_data(&sig[..]).drain();

        let spend_tx_arc = Arc::new(spend_tx);

        // 4. Validate and insert transaction into mempool
        let res = manager
            .validate_and_insert_transaction(spend_tx_arc.clone())
            .unwrap();
        assert_eq!(res, InsertionResult::Accepted(spend_tx_arc.id()));
        assert_eq!(manager.mempool().len(), 1);

        // 5. Generate new block template; verify spend_tx was selected and fee collected
        let template_with_tx = manager
            .get_block_template(miner_spk.clone(), vec![])
            .unwrap();
        assert_eq!(template_with_tx.block.transactions.len(), 2); // Coinbase + spend_tx
        assert_eq!(template_with_tx.total_fees, 10_000);
        assert_eq!(
            template_with_tx.block.transactions[0].outputs[0].value,
            BASE_BLOCK_SUBSIDY + 10_000
        );

        // 6. Mine and submit this block
        let block_final = mine_block(template_with_tx.block, target);
        manager.submit_block(block_final).unwrap();

        // 7. Verify transaction was evicted from mempool
        assert_eq!(manager.mempool().len(), 0);
    }

    #[test]
    fn test_mempool_double_spend_and_rbf() {
        let (manager, _temp_dir, keypair) = setup_test_mining_manager();
        let secp = Secp256k1::new();
        let (xonly_pk, _) = keypair.x_only_public_key();
        let miner_spk: ScriptPublicKey =
            jio_txscript::pay_to_pubkey_script(&xonly_pk.serialize()).into();

        // Mine 102 blocks so block 1 coinbase is mature
        let t1 = manager
            .get_block_template(miner_spk.clone(), vec![])
            .unwrap();
        let target = Uint256::from_compact_target_bits(t1.block.header.bits);
        let b1 = mine_block(t1.block, target);
        manager.submit_block(b1.clone()).unwrap();

        for _ in 2..=102 {
            let t = manager
                .get_block_template(miner_spk.clone(), vec![])
                .unwrap();
            let b = mine_block(t.block, target);
            manager.submit_block(b).unwrap();
        }

        let cb_outpoint = TransactionOutpoint::new(b1.transactions[0].id(), 0);

        // Tx1: Pays fee of 500 (outputs 499_999_500)
        let mut tx1 = Transaction::new(
            1,
            vec![TransactionInput::new(cb_outpoint, vec![], 0, 1)],
            vec![TransactionOutput::new(
                BASE_BLOCK_SUBSIDY - 500,
                miner_spk.clone(),
            )],
            0,
            SubnetworkId::from_bytes([0u8; 20]),
            0,
            vec![],
        );
        let sighash1 = calc_schnorr_signature_hash(&tx1, 0, SigHashType::ALL);
        let msg1 = secp256k1::Message::from_digest_slice(&sighash1.as_bytes()).unwrap();
        tx1.inputs[0].signature_script = ScriptBuilder::new()
            .add_data(&secp.sign_schnorr(&msg1, &keypair)[..])
            .drain();

        let tx1_arc = Arc::new(tx1);
        assert_eq!(
            manager
                .validate_and_insert_transaction(tx1_arc.clone())
                .unwrap(),
            InsertionResult::Accepted(tx1_arc.id())
        );
        assert_eq!(manager.mempool().len(), 1);

        // Tx2: Spends same outpoint but pays LOWER or equal fee (400) -> Should fail RBF
        let mut tx2_underpay = Transaction::new(
            1,
            vec![TransactionInput::new(cb_outpoint, vec![], 0, 1)],
            vec![TransactionOutput::new(
                BASE_BLOCK_SUBSIDY - 400,
                miner_spk.clone(),
            )],
            0,
            SubnetworkId::from_bytes([0u8; 20]),
            0,
            vec![1],
        );
        let sighash2 = calc_schnorr_signature_hash(&tx2_underpay, 0, SigHashType::ALL);
        let msg2 = secp256k1::Message::from_digest_slice(&sighash2.as_bytes()).unwrap();
        tx2_underpay.inputs[0].signature_script = ScriptBuilder::new()
            .add_data(&secp.sign_schnorr(&msg2, &keypair)[..])
            .drain();

        let tx2_res = manager.validate_and_insert_transaction(Arc::new(tx2_underpay));
        assert!(matches!(
            tx2_res,
            Err(MiningError::Mempool(
                crate::mempool::MempoolError::ReplacementUnderpaying(_, _)
            ))
        ));

        // Tx3: Spends same outpoint and pays HIGHER fee (5,000) -> Should succeed RBF and replace Tx1
        let mut tx3_rbf = Transaction::new(
            1,
            vec![TransactionInput::new(cb_outpoint, vec![], 0, 1)],
            vec![TransactionOutput::new(
                BASE_BLOCK_SUBSIDY - 5_000,
                miner_spk.clone(),
            )],
            0,
            SubnetworkId::from_bytes([0u8; 20]),
            0,
            vec![2],
        );
        let sighash3 = calc_schnorr_signature_hash(&tx3_rbf, 0, SigHashType::ALL);
        let msg3 = secp256k1::Message::from_digest_slice(&sighash3.as_bytes()).unwrap();
        tx3_rbf.inputs[0].signature_script = ScriptBuilder::new()
            .add_data(&secp.sign_schnorr(&msg3, &keypair)[..])
            .drain();

        let tx3_arc = Arc::new(tx3_rbf);
        assert_eq!(
            manager
                .validate_and_insert_transaction(tx3_arc.clone())
                .unwrap(),
            InsertionResult::Accepted(tx3_arc.id())
        );

        // Pool still has 1 tx (tx3 replaced tx1)
        assert_eq!(manager.mempool().len(), 1);
        assert!(!manager.mempool().contains_transaction(&tx1_arc.id()));
        assert!(manager.mempool().contains_transaction(&tx3_arc.id()));
    }

    #[test]
    fn test_orphan_pool_promotion_on_parent_confirmation() {
        let (manager, _temp_dir, keypair) = setup_test_mining_manager();
        let secp = Secp256k1::new();
        let (xonly_pk, _) = keypair.x_only_public_key();
        let miner_spk: ScriptPublicKey =
            jio_txscript::pay_to_pubkey_script(&xonly_pk.serialize()).into();

        // 1. Mine 102 blocks so block 1 coinbase is mature
        let t1 = manager
            .get_block_template(miner_spk.clone(), vec![])
            .unwrap();
        let target = Uint256::from_compact_target_bits(t1.block.header.bits);
        let b1 = mine_block(t1.block, target);
        manager.submit_block(b1.clone()).unwrap();

        for _ in 2..=102 {
            let t = manager
                .get_block_template(miner_spk.clone(), vec![])
                .unwrap();
            let b = mine_block(t.block, target);
            manager.submit_block(b).unwrap();
        }

        let cb_outpoint = TransactionOutpoint::new(b1.transactions[0].id(), 0);

        // 2. Parent tx spending block 1 coinbase
        let mut tx_parent = Transaction::new(
            1,
            vec![TransactionInput::new(cb_outpoint, vec![], 0, 1)],
            vec![TransactionOutput::new(
                BASE_BLOCK_SUBSIDY - 1000,
                miner_spk.clone(),
            )],
            0,
            SubnetworkId::from_bytes([0u8; 20]),
            0,
            vec![],
        );
        let sighash_parent = calc_schnorr_signature_hash(&tx_parent, 0, SigHashType::ALL);
        let msg_parent = secp256k1::Message::from_digest_slice(&sighash_parent.as_bytes()).unwrap();
        tx_parent.inputs[0].signature_script = ScriptBuilder::new()
            .add_data(&secp.sign_schnorr(&msg_parent, &keypair)[..])
            .drain();

        // 3. Child tx spending parent output 0
        let parent_outpoint = TransactionOutpoint::new(tx_parent.id(), 0);
        let mut tx_child = Transaction::new(
            1,
            vec![TransactionInput::new(parent_outpoint, vec![], 0, 1)],
            vec![TransactionOutput::new(
                BASE_BLOCK_SUBSIDY - 2000,
                miner_spk.clone(),
            )],
            0,
            SubnetworkId::from_bytes([0u8; 20]),
            0,
            vec![],
        );
        let sighash_child = calc_schnorr_signature_hash(&tx_child, 0, SigHashType::ALL);
        let msg_child = secp256k1::Message::from_digest_slice(&sighash_child.as_bytes()).unwrap();
        tx_child.inputs[0].signature_script = ScriptBuilder::new()
            .add_data(&secp.sign_schnorr(&msg_child, &keypair)[..])
            .drain();

        let tx_child_arc = Arc::new(tx_child);

        // 4. Insert Child BEFORE Parent exists in mempool -> Placed in OrphanPool
        let res_orphan = manager
            .validate_and_insert_transaction(tx_child_arc.clone())
            .unwrap();
        assert_eq!(res_orphan, InsertionResult::Orphan(tx_child_arc.id()));
        assert_eq!(manager.mempool().len(), 0); // Not in active transactions pool yet

        // 5. Now mine a block containing tx_parent
        let mut t_parent = manager
            .get_block_template(miner_spk.clone(), vec![])
            .unwrap();
        let mut block_txs = (*t_parent.block.transactions).clone();
        block_txs.push(tx_parent);
        let hash_merkle_root = consensus_core::merkle::calc_block_hash_merkle_root(&block_txs);
        let mut header = (*t_parent.block.header).clone();
        header.hash_merkle_root = hash_merkle_root;
        t_parent.block.header = Arc::new(header);
        t_parent.block.transactions = Arc::new(block_txs);

        let b_parent = mine_block(t_parent.block, target);
        manager.submit_block(b_parent).unwrap();

        // 6. Child transaction should now be automatically promoted into the active mempool!
        assert_eq!(manager.mempool().len(), 1);
        assert!(manager.mempool().contains_transaction(&tx_child_arc.id()));
    }
}
