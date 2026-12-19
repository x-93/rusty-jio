use std::sync::Arc;

use jio_consensus_core::block::Block;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, State as PowState};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MinerError {
    #[error("pow error: {0}")]
    Pow(String),
}

/// Searches `[start_nonce .. start_nonce + max_iters)` for a valid D2 `EpochScratchpad` + `HeavyHash` nonce.
/// Updates `block.header.nonce` and finalizes `block.header.hash` when found.
pub fn mine_block_with_scratchpad(
    block: &mut Block,
    scratchpad: Arc<EpochScratchpad>,
    start_nonce: u64,
    max_iters: u64,
) -> Result<bool, MinerError> {
    let state = PowState::with_epoch(&block.header, scratchpad)
        .map_err(|e| MinerError::Pow(e.to_string()))?;
    for offset in 0..max_iters {
        let nonce = start_nonce.wrapping_add(offset);
        let (passed, _) = state.check_pow(nonce);
        if passed {
            block.header.nonce = nonce;
            block.header.finalize();
            return Ok(true);
        }
    }
    Ok(false)
}

/// Convenience helper that builds the 4 MiB [`EpochScratchpad`] for `epoch_seed` and mines `block`.
pub fn mine_block(
    block: &mut Block,
    epoch_seed: Hash,
    start_nonce: u64,
    max_iters: u64,
) -> Result<bool, MinerError> {
    let scratchpad = Arc::new(EpochScratchpad::new(epoch_seed));
    mine_block_with_scratchpad(block, scratchpad, start_nonce, max_iters)
}
