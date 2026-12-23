use jio_consensus_core::quhash::{QuHash, QuHashError};
use jio_hashes::Hash;
use jio_p2p::core::P2pMessage;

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
