//! Client-side consensus models and transaction signing wrappers for `rusty-jio`.

pub mod error;
pub mod hash;
pub mod header;
pub mod input;
pub mod outpoint;
pub mod output;
pub mod result;
pub mod signing;
pub mod transaction;
pub mod utxo;

#[cfg(test)]
mod tests {
    use jio_consensus_core::constants::TX_VERSION;
    use jio_consensus_core::hashing::sighash_type::SigHashType;
    use jio_consensus_core::subnets::SubnetworkId;
    use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
    use jio_hashes::Hash;

    use crate::input::TransactionInput;
    use crate::outpoint::TransactionOutpoint;
    use crate::output::TransactionOutput;
    use crate::signing::calc_client_sighash;
    use crate::transaction::Transaction;
    use crate::utxo::UtxoEntry;

    #[test]
    fn client_tx_roundtrips_to_core_and_computes_sighash() {
        let spk = ScriptPublicKey::new(0, vec![0xab; 32]);
        let tx = Transaction {
            version: TX_VERSION,
            inputs: vec![TransactionInput {
                previous_outpoint: TransactionOutpoint {
                    transaction_id: Hash::from_u64_word(1),
                    index: 0,
                },
                signature_script: Vec::new(),
                sequence: 0,
                sig_op_count: 1,
            }],
            outputs: vec![TransactionOutput {
                value: 25_000,
                script_public_key: spk.clone(),
            }],
            lock_time: 0,
            subnetwork_id: SubnetworkId::NATIVE,
            gas: 0,
            payload: Vec::new(),
        };
        let entry = UtxoEntry {
            amount: 30_000,
            script_public_key: spk,
            block_daa_score: 1,
            is_coinbase: false,
        };
        let sighash = calc_client_sighash(&tx, &[entry], 0, SigHashType::All).unwrap();
        assert_ne!(sighash, Hash::ZERO);
        assert_ne!(tx.id(), Hash::ZERO);
    }
}
