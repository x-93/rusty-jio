use crate::model::RpcBlockVerboseData;
use jio_hashes::Hash;

pub fn build_verbose_data(
    selected_parent_hash: Hash,
    children_hashes: Vec<Hash>,
    merge_set_blues_hashes: Vec<Hash>,
    merge_set_reds_hashes: Vec<Hash>,
    is_chain_block: bool,
) -> RpcBlockVerboseData {
    RpcBlockVerboseData {
        selected_parent_hash,
        children_hashes,
        merge_set_blues_hashes,
        merge_set_reds_hashes,
        is_chain_block,
    }
}
