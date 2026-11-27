use crate::KType;
use crate::config::constants::consensus::*;
use crate::config::genesis::{GenesisBlock, create_genesis_header};
use crate::network::{NetworkId, NetworkType};
use jio_math::Uint256;

#[derive(Clone, Debug)]
pub struct Params {
    pub net: NetworkId,
    pub genesis: GenesisBlock,
    pub ghostdag_k: KType,
    pub timestamp_deviation_tolerance: u64,
    pub target_time_per_block: u64,
    pub max_difficulty_target: Uint256,
    pub max_block_mass: u64,

    pub pruning_depth: u64,
    pub finality_depth: u64,
    pub merge_depth: u64,
    pub max_block_level: u8,
    pub pruning_proof_m: u64,
    pub difficulty_window_size: usize,
    pub coinbase_payload_script_public_key_max_len: u8,
    pub max_coinbase_payload_len: usize,
    pub deflationary_phase_daa_score: u64,
    pub pre_deflationary_phase_base_subsidy: u64,
    pub mass_per_tx_byte: u64,
    pub mass_per_script_pub_key_byte: u64,
    pub mass_per_sig_op: u64,
    pub max_tx_inputs: usize,
    pub max_tx_outputs: usize,
    pub max_signature_script_len: usize,
    pub max_script_public_key_len: usize,
    pub coinbase_maturity: u64,
    pub mergeset_size_limit: u64,
    pub max_block_parents: u8,
    pub skip_proof_of_work: bool,
}

impl Params {
    pub fn new(
        net: NetworkId,
        genesis: GenesisBlock,
        ghostdag_k: KType,
        target_time_per_block: u64,
        max_difficulty_target: Uint256,
        max_block_mass: u64,
    ) -> Self {
        Self {
            net,
            genesis,
            ghostdag_k,
            timestamp_deviation_tolerance: NEW_TIMESTAMP_DEVIATION_TOLERANCE,
            target_time_per_block,
            max_difficulty_target,
            max_block_mass,
            pruning_depth: 185_798,
            finality_depth: LEGACY_FINALITY_DEPTH,
            merge_depth: 3600,
            max_block_level: 32,
            pruning_proof_m: PRUNING_PROOF_M,
            difficulty_window_size: LEGACY_DIFFICULTY_WINDOW_SIZE,
            coinbase_payload_script_public_key_max_len: 150,
            max_coinbase_payload_len: 204,
            deflationary_phase_daa_score: 15_778_800,
            pre_deflationary_phase_base_subsidy: 50_000_000_000,
            mass_per_tx_byte: 1,
            mass_per_script_pub_key_byte: 10,
            mass_per_sig_op: 1000,
            max_tx_inputs: 10_000,
            max_tx_outputs: 10_000,
            max_signature_script_len: 10_000,
            max_script_public_key_len: 10_000,
            coinbase_maturity: LEGACY_COINBASE_MATURITY,
            mergeset_size_limit: (ghostdag_k as u64) * 10,
            max_block_parents: 10,
            skip_proof_of_work: false,
        }
    }

    #[inline(always)]
    pub fn bps(&self) -> u64 {
        1000 / self.target_time_per_block.max(1)
    }

    #[inline(always)]
    pub fn difficulty_window_size(&self, _daa_score: u64) -> usize {
        self.difficulty_window_size
    }
}

pub fn default_mainnet_params() -> Params {
    let header = create_genesis_header(1, 1700000000, 0x1e7fffff);
    Params::new(
        NetworkId::new(NetworkType::Mainnet),
        GenesisBlock::new(header),
        LEGACY_DEFAULT_GHOSTDAG_K,
        1000, // 1 block per second = 1000 ms
        MAX_DIFFICULTY_TARGET,
        500_000,
    )
}

pub const DEVNET_PARAMS: Params = Params {
    net: NetworkId::new(NetworkType::Devnet),
    genesis: GenesisBlock {
        header: crate::header::Header {
            version: 1,
            parents_by_level: Vec::new(),
            hash_merkle_root: jio_hashes::Hash::from_bytes([0u8; 32]),
            accepted_id_merkle_root: jio_hashes::Hash::from_bytes([0u8; 32]),
            utxo_commitment: jio_hashes::Hash::from_bytes([0u8; 32]),
            timestamp: 1700000000,
            bits: 0x207fffff,
            nonce: 0,
            daa_score: 0,
            blue_work: jio_math::Uint192([0, 0, 0]),
            blue_score: 0,
            pruning_point: jio_hashes::Hash::from_bytes([0u8; 32]),
            hash: jio_hashes::Hash::from_bytes([0u8; 32]),
        },
        hash: jio_hashes::Hash::from_bytes([0u8; 32]),
        daa_score: 0,
        bits: 0x207fffff,
        timestamp: 1700000000,
    },
    ghostdag_k: 18,
    timestamp_deviation_tolerance: 132,
    target_time_per_block: 1000,
    max_difficulty_target: MAX_DIFFICULTY_TARGET,
    max_block_mass: 500_000,
    pruning_depth: 185_798,
    finality_depth: 86_400,
    merge_depth: 3600,
    max_block_level: 32,
    pruning_proof_m: 1000,
    difficulty_window_size: 2641,
    coinbase_payload_script_public_key_max_len: 150,
    max_coinbase_payload_len: 204,
    deflationary_phase_daa_score: 15_778_800,
    pre_deflationary_phase_base_subsidy: 50_000_000_000,
    mass_per_tx_byte: 1,
    mass_per_script_pub_key_byte: 10,
    mass_per_sig_op: 1000,
    max_tx_inputs: 10_000,
    max_tx_outputs: 10_000,
    max_signature_script_len: 10_000,
    max_script_public_key_len: 10_000,
    coinbase_maturity: 100,
    mergeset_size_limit: 180,
    max_block_parents: 10,
    skip_proof_of_work: false,
};

pub const MAINNET_PARAMS: Params = Params {
    net: NetworkId::new(NetworkType::Mainnet),
    genesis: GenesisBlock {
        header: crate::header::Header {
            version: 1,
            parents_by_level: Vec::new(),
            hash_merkle_root: jio_hashes::Hash::from_bytes([0u8; 32]),
            accepted_id_merkle_root: jio_hashes::Hash::from_bytes([0u8; 32]),
            utxo_commitment: jio_hashes::Hash::from_bytes([0u8; 32]),
            timestamp: 1700000000,
            bits: 0x207fffff,
            nonce: 0,
            daa_score: 0,
            blue_work: jio_math::Uint192([0, 0, 0]),
            blue_score: 0,
            pruning_point: jio_hashes::Hash::from_bytes([0u8; 32]),
            hash: jio_hashes::Hash::from_bytes([0u8; 32]),
        },
        hash: jio_hashes::Hash::from_bytes([0u8; 32]),
        daa_score: 0,
        bits: 0x207fffff,
        timestamp: 1700000000,
    },
    ghostdag_k: 18,
    timestamp_deviation_tolerance: 132,
    target_time_per_block: 1000,
    max_difficulty_target: MAX_DIFFICULTY_TARGET,
    max_block_mass: 500_000,
    pruning_depth: 185_798,
    finality_depth: 86_400,
    merge_depth: 3600,
    max_block_level: 32,
    pruning_proof_m: 1000,
    difficulty_window_size: 2641,
    coinbase_payload_script_public_key_max_len: 150,
    max_coinbase_payload_len: 204,
    deflationary_phase_daa_score: 15_778_800,
    pre_deflationary_phase_base_subsidy: 50_000_000_000,
    mass_per_tx_byte: 1,
    mass_per_script_pub_key_byte: 10,
    mass_per_sig_op: 1000,
    max_tx_inputs: 10_000,
    max_tx_outputs: 10_000,
    max_signature_script_len: 10_000,
    max_script_public_key_len: 10_000,
    coinbase_maturity: 100,
    mergeset_size_limit: 180,
    max_block_parents: 10,
    skip_proof_of_work: false,
};
