//! WASM PoW helpers.

use std::sync::Arc;

use jio_consensus_core::header::Header;
use jio_hashes::Hash;

use crate::matrix::PowError;
use crate::{EpochScratchpad, State};

/// Computes PoW hash for a header and nonce using a per-header scratchpad.
pub fn compute_pow(header: &Header, nonce: u64) -> Result<Hash, PowError> {
    Ok(State::try_new(header)?.calculate_pow(nonce))
}

/// Computes PoW hash for a header and nonce using a shared epoch [`EpochScratchpad`]
/// (matching consensus validation without reallocating 4 MiB per call).
pub fn compute_pow_with_epoch(
    header: &Header,
    scratchpad: Arc<EpochScratchpad>,
    nonce: u64,
) -> Result<Hash, PowError> {
    Ok(State::with_epoch(header, scratchpad)?.calculate_pow(nonce))
}
