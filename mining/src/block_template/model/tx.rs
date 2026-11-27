use consensus_core::block::Block;
use jio_hashes::Hash;

#[derive(Debug, Clone)]
pub struct BlockTemplate {
    pub block: Block,
    pub selected_parent_hash: Hash,
    pub blue_score: u64,
    pub daa_score: u64,
    pub bits: u32,
    pub total_fees: u64,
    pub total_mass: u64,
    pub is_synced: bool,
}
