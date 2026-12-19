//! Mempool, fee-rate prioritization, and block template builder for `rusty-jio`.

pub mod block_template;
pub mod feerate;
pub mod mempool;

#[cfg(test)]
mod tests {
    use jio_consensus_core::coinbase::CoinbaseData;
    use jio_consensus_core::constants::{SOMPI_PER_JIO, TX_VERSION};
    use jio_consensus_core::subnets::SubnetworkId;
    use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
    use jio_consensus_core::tx::{
        Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
    };
    use jio_hashes::Hash;

    use crate::block_template::{BlockTemplateRequest, build_block_template};
    use crate::mempool::Mempool;

    #[test]
    fn mempool_orders_by_fee_rate_and_builds_valid_block_template() {
        let spk = ScriptPublicKey::new(0, vec![0xaa; 34]);
        let mut mempool = Mempool::new(500_000, 1);

        let low_fee_tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(1), 0),
                Vec::new(),
                0,
                1,
            )],
            vec![TransactionOutput::new(10_000, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let high_fee_tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(
                TransactionOutpoint::new(Hash::from_u64_word(2), 0),
                Vec::new(),
                0,
                1,
            )],
            vec![TransactionOutput::new(10_000, spk.clone())],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );

        mempool
            .insert(low_fee_tx.clone(), 1_000, 1_000)
            .expect("low");
        mempool
            .insert(high_fee_tx.clone(), 1_000, 10_000)
            .expect("high");

        let block = build_block_template(
            &mempool,
            &BlockTemplateRequest {
                parents: vec![Hash::from_u64_word(99)],
                timestamp_ms: 1_700_000_000_000,
                bits: 0x207f_ffff,
                daa_score: 1,
                blue_work: 1.into(),
                blue_score: 1,
                pruning_point: Hash::ZERO,
                utxo_commitment: Hash::ZERO,
                base_subsidy: 500 * SOMPI_PER_JIO,
                coinbase_data: CoinbaseData {
                    script_public_key: spk,
                    extra_data: b"miner".to_vec(),
                },
                max_block_mass: 500_000,
            },
        )
        .expect("template built");

        assert!(block.verify_merkle_root());
        assert_eq!(block.transactions.len(), 3);
        assert!(block.transactions[0].is_coinbase());
        assert_eq!(block.transactions[1].id(), high_fee_tx.id());
        assert_eq!(block.transactions[2].id(), low_fee_tx.id());
        assert_eq!(
            block.transactions[0].outputs[0].value,
            500 * SOMPI_PER_JIO + 11_000
        );
    }
}
