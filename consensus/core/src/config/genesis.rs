use crate::block::Block;
use crate::header::Header;
use crate::tx::Transaction;
use jio_hashes::Hash;

#[derive(Clone, Debug)]
pub struct GenesisBlock {
    pub header: Header,
    pub hash: Hash,
    pub daa_score: u64,
    pub bits: u32,
    pub timestamp: u64,
}

impl GenesisBlock {
    pub fn new(header: Header) -> Self {
        let hash = header.hash;
        let daa_score = header.daa_score;
        let bits = header.bits;
        let timestamp = header.timestamp;
        Self {
            header,
            hash,
            daa_score,
            bits,
            timestamp,
        }
    }

    pub fn build_genesis_transactions(&self) -> Vec<Transaction> {
        Vec::new()
    }

    pub fn to_block(&self) -> Block {
        Block::from_header(self.header.clone())
    }
}

impl From<&GenesisBlock> for Header {
    fn from(genesis: &GenesisBlock) -> Self {
        genesis.header.clone()
    }
}

impl From<GenesisBlock> for Header {
    fn from(genesis: GenesisBlock) -> Self {
        genesis.header
    }
}

pub fn create_genesis_header(version: u16, timestamp: u64, bits: u32) -> Header {
    Header::new(
        version,
        vec![vec![]], // Genesis has no parents
        Hash::from_bytes([0u8; 32]),
        Hash::from_bytes([0u8; 32]),
        Hash::from_bytes([0u8; 32]),
        timestamp,
        bits,
        0,
        0,
        0.into(),
        0,
        Hash::from_bytes([0u8; 32]),
    )
}
