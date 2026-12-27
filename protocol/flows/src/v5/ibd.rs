use std::collections::HashSet;

use jio_consensus_core::quhash::{QuHash, QuHashError};
use jio_hashes::Hash;
use jio_p2p::common::MAX_BLOCK_LOCATOR_HASHES;
use jio_p2p::core::P2pMessage;

/// Builds an exponentially-spaced block locator walking backward from `start`
/// (`step = 1` for the first 10 emitted entries, then doubling `step` each hop),
/// strictly bounded by `limit.min(MAX_BLOCK_LOCATOR_HASHES)` and guarded against cycles.
pub fn build_exponential_locator<F>(start: Hash, limit: usize, mut parent_of: F) -> Vec<Hash>
where
    F: FnMut(Hash) -> Option<Hash>,
{
    let effective_limit = limit.min(MAX_BLOCK_LOCATOR_HASHES);
    if effective_limit == 0 || start == Hash::ZERO {
        return Vec::new();
    }

    let mut locator = Vec::with_capacity(effective_limit.min(32));
    let mut seen = HashSet::new();
    let mut cursor = start;
    let mut step = 1usize;
    let mut dist = 0usize;
    let mut last_seen_hash = start;

    while locator.len() < effective_limit && seen.insert(cursor) {
        last_seen_hash = cursor;
        if dist == 0 {
            locator.push(cursor);
            if locator.len() >= 10 {
                step = step.saturating_mul(2);
            }
            dist = step;
        }
        dist = dist.saturating_sub(1);
        match parent_of(cursor) {
            Some(parent) if parent != Hash::ZERO => cursor = parent,
            _ => break,
        }
    }

    // Ensure the earliest reachable ancestor (e.g., genesis) is included when space remains.
    if locator.len() < effective_limit
        && locator.last().copied() != Some(last_seen_hash)
    {
        locator.push(last_seen_hash);
    }

    locator
}

/// Stateful Initial Block Download (IBD) verifier for `QuHashSnapshot` chunks.
#[derive(Debug, Default)]
pub struct IbdSession {
    pub expected_commitment: Option<Hash>,
    pub verified_quhash: Option<QuHash>,
    pub chunks_received: u64,
}

impl IbdSession {
    pub fn new(expected_commitment: Hash) -> Self {
        Self {
            expected_commitment: Some(expected_commitment),
            verified_quhash: None,
            chunks_received: 0,
        }
    }

    /// Processes an incoming `PruningPointUtxoChunk`, verifying its `QuHashSnapshot`
    /// against `expected_commitment`.
    pub fn handle_utxo_chunk(
        &mut self,
        msg: P2pMessage,
    ) -> Result<Option<P2pMessage>, QuHashError> {
        if let P2pMessage::PruningPointUtxoChunk {
            snapshot: Some(snap),
            is_final,
        } = msg
        {
            self.chunks_received = self.chunks_received.saturating_add(1);
            if let Some(expected) = self.expected_commitment {
                let qh = QuHash::from_verified_snapshot(snap, &expected)?;
                self.verified_quhash = Some(qh);
            }
            if !is_final {
                return Ok(Some(P2pMessage::RequestPruningPointUtxos {
                    pruning_point: self.expected_commitment.unwrap_or(Hash::ZERO),
                    offset: self.chunks_received,
                }));
            }
        }
        Ok(None)
    }
}
