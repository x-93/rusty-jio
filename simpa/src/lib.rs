//! BlockDAG simulator (`simpa`) for exercising multi-block mining on devnet/simnet.

use jio_addresses::{Address, Prefix};
use jio_consensus_core::network::{NetworkId, NetworkType};
use jio_daemon::{DaemonError, JiopadNode, NodeConfig};
use jio_hashes::Hash;

/// Mines `blocks` sequential/DAG blocks on an in-memory [`JiopadNode`] and returns their hashes.
pub fn run_simulation(blocks: usize) -> Result<Vec<Hash>, DaemonError> {
    let node = JiopadNode::new_in_memory(NodeConfig {
        network: NetworkId::new(NetworkType::Simnet),
        ..NodeConfig::default()
    })?;
    let miner_addr = Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"simpa-miner").encode();
    let mut mined = Vec::with_capacity(blocks);
    for _ in 0..blocks {
        if let Some(hash) = node.mine_one_block(&miner_addr, 100_000)? {
            mined.push(hash);
        }
    }
    Ok(mined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simpa_mines_multiple_blocks() {
        let hashes = run_simulation(3).unwrap();
        assert_eq!(hashes.len(), 3);
    }
}
