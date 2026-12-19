//! Block header hashing.

use jio_hashes::{BlockHash, Hash, HasherBase};

use crate::header::Header;

/// Computes the canonical deterministic hash of a [`Header`] (excluding `header.hash`).
pub fn hash(header: &Header) -> Hash {
    hash_header_fields(header, header.timestamp, header.nonce)
}

/// Alias for [`hash`].
pub fn hash_header(header: &Header) -> Hash {
    hash(header)
}

/// Computes the pre-PoW hash of a [`Header`] with `timestamp` and `nonce` zeroed
/// so the header commitment stays invariant while mining over nonces/timestamps.
pub fn hash_header_pre_pow(header: &Header) -> Hash {
    hash_header_fields(header, 0, 0)
}

fn hash_header_fields(header: &Header, timestamp: u64, nonce: u64) -> Hash {
    let mut hasher = BlockHash::new();
    hasher
        .update(header.version.to_le_bytes())
        .update((header.parents_by_level.len() as u64).to_le_bytes());
    for level in &header.parents_by_level {
        hasher.update((level.len() as u64).to_le_bytes());
        for parent in level {
            hasher.update(parent);
        }
    }
    hasher
        .update(header.hash_merkle_root)
        .update(header.accepted_id_merkle_root)
        .update(header.utxo_commitment)
        .update(timestamp.to_le_bytes())
        .update(header.bits.to_le_bytes())
        .update(nonce.to_le_bytes())
        .update(header.daa_score.to_le_bytes())
        .update(header.blue_work.to_le_bytes())
        .update(header.blue_score.to_le_bytes())
        .update(header.pruning_point);
    hasher.finalize()
}
