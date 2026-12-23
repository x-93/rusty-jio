//! WASM-compatible consensus helpers for `rusty-jio`.

pub use jio_consensus_core as core;
pub use jio_quhash::{QuHash, QuHashSnapshot};

use std::sync::Arc;

use jio_consensus_core::header::Header;
use jio_consensus_core::tx::Transaction;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, State as PowState};

/// Computes the non-malleable transaction ID for a [`Transaction`].
pub fn compute_tx_id(tx: &Transaction) -> Hash {
    jio_consensus_core::hashing::tx::id(tx)
}

/// Evaluates D2 `EpochScratchpad` + `HeavyHash` PoW for `header` at `nonce`.
pub fn check_header_pow(
    header: &Header,
    epoch_seed: Hash,
    nonce: u64,
) -> Result<(bool, jio_math::Uint256), String> {
    let pad = Arc::new(EpochScratchpad::new(epoch_seed));
    let state = PowState::with_epoch(header, pad).map_err(|e| e.to_string())?;
    Ok(state.check_pow(nonce))
}

/// Verifies a JSON-serialized [`QuHashSnapshot`] against `expected_commitment`.
pub fn verify_quhash_snapshot_json(
    snapshot_json: &str,
    expected_commitment: &Hash,
) -> Result<QuHash, String> {
    let snapshot: QuHashSnapshot =
        serde_json::from_str(snapshot_json).map_err(|e| e.to_string())?;
    QuHash::from_verified_snapshot(snapshot, expected_commitment).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_quhash_snapshot_json_roundtrip_verifies() {
        let mut qh = QuHash::new();
        qh.add_element(b"utxo-1").unwrap();
        let commitment = qh.finalize();
        let json = serde_json::to_string(&qh.snapshot()).unwrap();
        let verified = verify_quhash_snapshot_json(&json, &commitment).unwrap();
        assert_eq!(verified.finalize(), commitment);
    }
}
