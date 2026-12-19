//! Genesis block specification and deterministic header/block construction.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use jio_merkle::calc_merkle_root;
use serde::{Deserialize, Serialize};

use crate::BlueWorkType;
use crate::block::Block;
use crate::coinbase::{CoinbaseData, CoinbasePayloadData};
use crate::constants::{BLOCK_VERSION, TX_VERSION};
use crate::hashing;
use crate::header::Header;
use crate::subnets::SubnetworkId;
use crate::tx::Transaction;
use crate::tx::script_public_key::ScriptPublicKey;

/// Genesis block specification used to derive the canonical genesis header and block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct GenesisBlock {
    /// Deterministic genesis block hash.
    pub hash: Hash,
    /// Block protocol version.
    pub version: u16,
    /// Merkle root of genesis transactions.
    pub hash_merkle_root: Hash,
    /// Initial UTXO set commitment.
    pub utxo_commitment: Hash,
    /// Genesis timestamp in milliseconds.
    pub timestamp: u64,
    /// Genesis compact difficulty bits.
    pub bits: u32,
    /// Genesis PoW nonce.
    pub nonce: u64,
    /// Initial DAA score.
    pub daa_score: u64,
    /// Initial accumulated blue work.
    pub blue_work: BlueWorkType,
    /// Initial blue score.
    pub blue_score: u64,
    /// Coinbase extra data / genesis tag.
    pub coinbase_payload: Vec<u8>,
}

impl GenesisBlock {
    /// Constructs a deterministic [`GenesisBlock`] from network genesis parameters.
    pub fn build(timestamp: u64, bits: u32, nonce: u64, tag: &[u8]) -> Self {
        let coinbase_meta = CoinbasePayloadData {
            blue_score: 0,
            subsidy: 0,
            miner_data: CoinbaseData {
                script_public_key: ScriptPublicKey::default(),
                extra_data: tag.to_vec(),
            },
        };
        let coinbase_payload = coinbase_meta
            .serialize_payload()
            .expect("genesis tag fits coinbase bounds");
        let coinbase_tx = Transaction::new(
            TX_VERSION,
            Vec::new(),
            Vec::new(),
            0,
            SubnetworkId::COINBASE,
            0,
            coinbase_payload.clone(),
        );
        let hash_merkle_root = calc_merkle_root(&[hashing::tx::hash(&coinbase_tx)]);
        let header = Header::new_finalized(
            BLOCK_VERSION,
            Vec::new(),
            hash_merkle_root,
            Hash::ZERO,
            Hash::ZERO,
            timestamp,
            bits,
            nonce,
            0,
            0.into(),
            0,
            Hash::ZERO,
        );
        Self {
            hash: header.hash,
            version: BLOCK_VERSION,
            hash_merkle_root,
            utxo_commitment: Hash::ZERO,
            timestamp,
            bits,
            nonce,
            daa_score: 0,
            blue_work: 0.into(),
            blue_score: 0,
            coinbase_payload,
        }
    }

    /// Builds the genesis coinbase transaction list.
    pub fn build_genesis_transactions(&self) -> Vec<Transaction> {
        vec![Transaction::new(
            TX_VERSION,
            Vec::new(),
            Vec::new(),
            0,
            SubnetworkId::COINBASE,
            0,
            self.coinbase_payload.clone(),
        )]
    }

    /// Converts this [`GenesisBlock`] into its canonical finalized [`Header`].
    pub fn to_header(&self) -> Header {
        Header::new_finalized(
            self.version,
            Vec::new(),
            self.hash_merkle_root,
            Hash::ZERO,
            self.utxo_commitment,
            self.timestamp,
            self.bits,
            self.nonce,
            self.daa_score,
            self.blue_work,
            self.blue_score,
            Hash::ZERO,
        )
    }

    /// Builds the full genesis [`Block`] including its coinbase transaction.
    pub fn to_block(&self) -> Block {
        Block::new(self.to_header(), self.build_genesis_transactions())
    }
}

/// Legacy minimal genesis descriptor retained for lightweight config contexts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GenesisConfig {
    /// Genesis block hash.
    pub hash: Hash,
    /// Genesis timestamp in milliseconds.
    pub timestamp_ms: u64,
}
