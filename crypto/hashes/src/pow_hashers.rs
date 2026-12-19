//! Domain-separated proof-of-work, BLAKE3-XOF expansion, and HeavyHash functions.

use crate::Hash;
use crate::hashers::{Hasher, HasherBase, HeavyHash, PowScratchpadHash, ProofOfWorkHash};

/// Cached Stage 1 BLAKE3 midstate bound to a block's `pre_pow_hash`.
///
/// Each nonce evaluation feeds `(pre_pow_hash(32) || timestamp_ms(8) || reserved(16) || nonce(8))`,
/// totaling exactly 64 bytes so Stage 1 executes in a single BLAKE3 compression block.
#[derive(Clone)]
pub struct PowMidstate {
    inner: ProofOfWorkHash,
}

impl PowMidstate {
    /// Initializes a Stage 1 midstate bound to `pre_pow_hash`.
    #[inline(always)]
    pub fn new(pre_pow_hash: &Hash) -> Self {
        let mut inner = ProofOfWorkHash::new();
        inner.update(pre_pow_hash);
        Self { inner }
    }

    /// Evaluates Stage 1 PoW hash for `(timestamp_ms, nonce)` using the cached midstate.
    #[inline(always)]
    pub fn finalize_nonce(&self, timestamp_ms: u64, nonce: u64) -> Hash {
        let mut hasher = self.inner.clone();
        hasher
            .update(timestamp_ms.to_le_bytes())
            .update([0_u8; 16])
            .update(nonce.to_le_bytes());
        hasher.finalize()
    }
}

/// Stage 1 PoW hash: binds `pre_pow_hash`, `timestamp_ms`, 16-byte reserved padding,
/// and `nonce` into a single 64-byte BLAKE3 compression under `ProofOfWorkHash`.
pub fn pow_hash(pre_pow_hash: &Hash, timestamp_ms: u64, nonce: u64) -> Hash {
    PowMidstate::new(pre_pow_hash).finalize_nonce(timestamp_ms, nonce)
}

/// Creates a streaming [`blake3::OutputReader`] for deterministic epoch/template
/// scratchpad generation under the `PowScratchpad` domain separator.
pub fn scratchpad_xof(epoch_seed: &Hash) -> blake3::OutputReader {
    let mut hasher = PowScratchpadHash::new();
    hasher.update(epoch_seed);
    hasher.finalize_xof()
}

/// Fills `dest` deterministically using BLAKE3-XOF under the `PowScratchpad` domain separator.
pub fn expand_xof(epoch_seed: &Hash, dest: &mut [u8]) {
    let mut reader = scratchpad_xof(epoch_seed);
    reader.fill(dest);
}

/// Stage 3 HeavyHash: finalizes the mixed 32-byte digest under the `HeavyHash` domain separator.
pub fn heavy_hash(mixed: &[u8; crate::HASH_SIZE]) -> Hash {
    HeavyHash::hash(mixed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ZERO_HASH;

    #[test]
    fn pow_and_heavy_hash_are_domain_separated_and_sensitive() {
        let midstate = PowMidstate::new(&ZERO_HASH);
        let h0 = midstate.finalize_nonce(1_700_000_000_000, 0);
        assert_eq!(h0, pow_hash(&ZERO_HASH, 1_700_000_000_000, 0));

        let h1 = midstate.finalize_nonce(1_700_000_000_000, 1);
        let h2 = midstate.finalize_nonce(1_700_000_000_001, 0);
        assert_ne!(h0, h1);
        assert_ne!(h0, h2);

        let mixed = heavy_hash(&h0.as_bytes());
        assert_ne!(mixed, h0);
        assert_eq!(mixed, heavy_hash(&h0.as_bytes()));
    }

    #[test]
    fn xof_expansion_is_deterministic_and_stream_consistent() {
        let mut full = [0_u8; 128];
        expand_xof(&ZERO_HASH, &mut full);

        let mut reader = scratchpad_xof(&ZERO_HASH);
        let mut first = [0_u8; 64];
        let mut second = [0_u8; 64];
        reader.fill(&mut first);
        reader.fill(&mut second);

        assert_eq!(&full[..64], &first);
        assert_eq!(&full[64..], &second);
    }
}
