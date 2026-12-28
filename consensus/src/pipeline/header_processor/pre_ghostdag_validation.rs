//! Pre-GHOSTDAG header structural validation.

use jio_consensus_core::config::params::Params;
use jio_consensus_core::constants::BLOCK_VERSION;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::header::Header;

use crate::errors::ConsensusError;

/// Validates header version, timestamp, and parent count bounds prior to GHOSTDAG ordering.
pub fn validate_header_pre_ghostdag(
    header: &Header,
    params: &Params,
) -> Result<(), ConsensusError> {
    if header.version != BLOCK_VERSION {
        return Err(ConsensusCoreError::UnsupportedVersion(header.version).into());
    }
    if header.timestamp == 0 {
        return Err(ConsensusCoreError::ZeroTimestamp.into());
    }
    let parents = header.direct_parents();
    if parents.is_empty() {
        return Err(ConsensusCoreError::MissingParents.into());
    }
    let max_parents = usize::from(params.max_block_parents);
    if parents.len() > max_parents {
        return Err(ConsensusCoreError::from(BlockError::TooManyParents {
            actual: parents.len(),
            max: max_parents,
        })
        .into());
    }
    Ok(())
}
