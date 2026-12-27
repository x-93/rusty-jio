//! Pre-PoW header validation: cached hash integrity, parent uniqueness, existence, and validity.

use std::collections::HashSet;

use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::hashing;
use jio_consensus_core::header::Header;
use jio_database::db::KeyValueStore;

use crate::errors::ConsensusError;
use crate::model::stores::headers::DbHeadersStore;
use crate::model::stores::statuses::DbStatusesStore;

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

/// Validates pre-PoW header invariants and additionally rejects any block referencing
/// a parent marked [`BlockStatus::StatusInvalid`].
pub fn validate_header_pre_pow_with_statuses<S: KeyValueStore>(
    header: &Header,
    headers: &DbHeadersStore<S>,
    statuses: &DbStatusesStore<S>,
) -> Result<(), ConsensusError> {
    validate_header_pre_pow(header, headers)?;
    for &parent in header.direct_parents() {
        if matches!(statuses.get(parent)?, Some(BlockStatus::StatusInvalid)) {
            return Err(ConsensusCoreError::from(BlockError::InvalidParent(parent)).into());
        }
    }
    Ok(())
}
