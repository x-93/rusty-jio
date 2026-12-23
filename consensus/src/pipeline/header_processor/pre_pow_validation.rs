//! Pre-PoW header validation: cached hash integrity, parent uniqueness, and parent existence.

use std::collections::HashSet;

use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::hashing;
use jio_consensus_core::header::Header;
use jio_database::db::KeyValueStore;

use crate::errors::ConsensusError;
use crate::model::stores::headers::DbHeadersStore;

pub fn validate_header_pre_pow<S: KeyValueStore>(
    header: &Header,
    headers: &DbHeadersStore<S>,
) -> Result<(), ConsensusError> {
    if header.hash != hashing::header::hash(header) {
        return Err(ConsensusCoreError::InvalidHeaderHash.into());
    }
    let parents = header.direct_parents();
    let mut seen = HashSet::with_capacity(parents.len());
    for parent in parents {
        if !seen.insert(*parent) {
            return Err(ConsensusCoreError::from(BlockError::DuplicateParent(*parent)).into());
        }
        if !headers.has(*parent)? {
            return Err(ConsensusError::MissingParent(*parent));
        }
    }
    Ok(())
}
