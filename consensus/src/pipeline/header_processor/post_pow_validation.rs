//! Post-PoW header validation: D2 `EpochScratchpad` + `HeavyHash` target verification.

use std::sync::Arc;

use jio_consensus_core::header::Header;
use jio_pow::{EpochScratchpad, State as PowState};

use crate::errors::ConsensusError;

pub fn validate_header_pow(
    header: &Header,
    scratchpad: Arc<EpochScratchpad>,
) -> Result<(), ConsensusError> {
    let (passed, _) = PowState::with_epoch(header, scratchpad)?.check_pow(header.nonce);
    if !passed {
        return Err(ConsensusError::InvalidPow);
    }
    Ok(())
}
