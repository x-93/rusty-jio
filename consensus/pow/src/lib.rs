//! Proof-of-work state, 4 MB epoch BLAKE3-XOF scratchpad, HeavyHash matrix, and compact target verification.

pub mod matrix;
pub mod wasm;
pub mod xoshiro;

use std::sync::Arc;

use jio_consensus_core::BlockLevel;
use jio_consensus_core::header::Header;
use jio_hashes::Hash;
use jio_hashes::pow_hashers::{PowMidstate, scratchpad_xof};
use jio_math::U256;

use crate::matrix::{Matrix, PowError};

/// Default epoch scratchpad size in bytes (4 MiB) for memory/QRAM-hard PoW.
pub const EPOCH_SCRATCHPAD_BYTES: usize = 4 * 1024 * 1024;

/// Number of `u64` words in the default 4 MiB epoch scratchpad (`2^19`).
pub const EPOCH_SCRATCHPAD_WORDS: usize = EPOCH_SCRATCHPAD_BYTES / size_of::<u64>();

/// Number of sequential data-dependent scratchpad reads per nonce evaluation.
pub const MEMORY_MIX_ROUNDS: usize = 16;

/// Heap-allocated epoch-scoped BLAKE3-XOF scratchpad for data-dependent PoW mixing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpochScratchpad {
    epoch_seed: Hash,
    words: Vec<u64>,
    mask: usize,
}

impl EpochScratchpad {
    /// Generates the default 4 MiB epoch scratchpad deterministically from `epoch_seed`.
    pub fn new(epoch_seed: Hash) -> Self {
        Self::with_words(epoch_seed, EPOCH_SCRATCHPAD_WORDS)
            .expect("default EPOCH_SCRATCHPAD_WORDS is a non-zero power of two")
    }

    /// Generates an epoch scratchpad with `num_words` `u64` entries (must be a power of two).
    pub fn with_words(epoch_seed: Hash, num_words: usize) -> Result<Self, PowError> {
        if num_words == 0 || !num_words.is_power_of_two() {
            return Err(PowError::InvalidScratchpadLength(num_words));
        }
        let mut reader = scratchpad_xof(&epoch_seed);
        let mut words = Vec::with_capacity(num_words);
        let mut chunk = [0_u8; 4096];
        let mut remaining = num_words;
        while remaining > 0 {
            let batch_words = remaining.min(chunk.len() / 8);
            let batch_bytes = batch_words * 8;
            reader.fill(&mut chunk[..batch_bytes]);
            for raw in chunk[..batch_bytes].chunks_exact(8) {
                words.push(u64::from_le_bytes(raw.try_into().expect("8-byte word")));
            }
            remaining -= batch_words;
        }
        Ok(Self {
            epoch_seed,
            words,
            mask: num_words - 1,
        })
    }

    /// Returns the epoch seed hash used to generate this scratchpad.
    pub const fn epoch_seed(&self) -> Hash {
        self.epoch_seed
    }

    /// Returns the number of `u64` words in this scratchpad.
    pub fn len_words(&self) -> usize {
        self.words.len()
    }

    /// Performs [`MEMORY_MIX_ROUNDS`] sequential data-dependent lookups into the scratchpad
    /// using ARX mixing so each read index depends on the previous fetched word.
    pub fn mix(&self, stage1: Hash) -> Hash {
        let words = &self.words[..=self.mask];
        let mut state = stage1.to_le_u64();
        for _ in 0..MEMORY_MIX_ROUNDS {
            let idx = (state[0] as usize) & self.mask;
            let word = words[idx];
            state[0] = state[0].wrapping_add(word).rotate_left(23) ^ state[1];
            state[1] = state[1].wrapping_add(state[2]).rotate_left(17) ^ word;
            state[2] = state[2].wrapping_add(state[3]).rotate_left(31) ^ state[0];
            state[3] = state[3].wrapping_add(state[0]).rotate_left(13) ^ state[2];
        }
        Hash::from_le_u64(state)
    }
}

/// PoW evaluation state cached per block header template.
#[derive(Clone)]
pub struct State {
    midstate: PowMidstate,
    timestamp_ms: u64,
    scratchpad: Arc<EpochScratchpad>,
    matrix: Matrix,
    target: U256,
}

impl State {
    /// Initializes PoW state for `header` using a shared `scratchpad`.
    pub fn with_epoch(header: &Header, scratchpad: Arc<EpochScratchpad>) -> Result<Self, PowError> {
        let pre_pow_hash = header.pre_pow_hash();
        let matrix = Matrix::try_generate(pre_pow_hash.as_bytes())?;
        let target =
            compact_to_target(header.bits).ok_or(PowError::InvalidCompactTarget(header.bits))?;
        Ok(Self {
            midstate: PowMidstate::new(&pre_pow_hash),
            timestamp_ms: header.timestamp,
            scratchpad,
            matrix,
            target,
        })
    }

    /// Initializes standalone PoW state for `header` using a scratchpad seeded by `pre_pow_hash`.
    pub fn try_new(header: &Header) -> Result<Self, PowError> {
        let pre_pow_hash = header.pre_pow_hash();
        let scratchpad = Arc::new(EpochScratchpad::new(pre_pow_hash));
        Self::with_epoch(header, scratchpad)
    }

    /// Evaluates the three-stage PoW digest for `nonce`:
    /// Stage 1 (`PowMidstate` 64 B compression) -> Stage 2 (`EpochScratchpad` dependent reads)
    /// -> Stage 3 (`Matrix::heavy_hash`).
    pub fn calculate_pow(&self, nonce: u64) -> Hash {
        let stage1 = self.midstate.finalize_nonce(self.timestamp_ms, nonce);
        let mixed = self.scratchpad.mix(stage1);
        self.matrix.heavy_hash(mixed)
    }

    /// Verifies `nonce` against the decoded target, returning `(passed, pow_value)`.
    pub fn check_pow(&self, nonce: u64) -> (bool, U256) {
        let pow = self.calculate_pow(nonce);
        let value = U256::from_le_bytes(pow.as_bytes());
        (value <= self.target, value)
    }
}

/// Decodes a 32-bit compact difficulty representation (`bits`) into a [`U256`] target.
///
/// Format: highest 8 bits = byte length (`exponent`), lower 24 bits = mantissa.
/// Rejects zero mantissa, negative sign bit (`0x0080_0000`), and targets overflowing 256 bits.
pub fn compact_to_target(bits: u32) -> Option<U256> {
    let exponent = (bits >> 24) as usize;
    let mantissa = bits & 0x00ff_ffff;
    if exponent == 0 || exponent > 32 || mantissa == 0 || (mantissa & 0x0080_0000) != 0 {
        return None;
    }

    let mut bytes = [0_u8; 32];
    if exponent <= 3 {
        let shifted = mantissa >> (8 * (3 - exponent));
        if shifted == 0 {
            return None;
        }
        let le = shifted.to_le_bytes();
        bytes[..exponent].copy_from_slice(&le[..exponent]);
    } else {
        let offset = exponent - 3;
        bytes[offset] = (mantissa & 0xff) as u8;
        bytes[offset + 1] = ((mantissa >> 8) & 0xff) as u8;
        bytes[offset + 2] = ((mantissa >> 16) & 0xff) as u8;
    }
    Some(U256::from_le_bytes(bytes))
}

/// Encodes a [`U256`] target into canonical 32-bit compact difficulty representation (`bits`).
///
/// Targets exceeding the maximum representable compact target (`0x207f_ffff`) clamp to `0x207f_ffff`.
pub fn target_to_compact(target: U256) -> u32 {
    if target.is_zero() {
        return 0;
    }
    let be = target.to_be_bytes();
    let first_non_zero = be
        .iter()
        .position(|&b| b != 0)
        .expect("non-zero U256 has a non-zero byte");
    let mut size = 32 - first_non_zero;
    let mut mantissa: u32 = if size <= 3 {
        let mut val = 0_u32;
        for &b in &be[first_non_zero..] {
            val = (val << 8) | u32::from(b);
        }
        val << (8 * (3 - size))
    } else {
        (u32::from(be[first_non_zero]) << 16)
            | (u32::from(be[first_non_zero + 1]) << 8)
            | u32::from(be[first_non_zero + 2])
    };

    if (mantissa & 0x0080_0000) != 0 {
        if size >= 32 {
            return 0x207f_ffff;
        }
        mantissa >>= 8;
        size += 1;
    }
    ((size as u32) << 24) | (mantissa & 0x00ff_ffff)
}

/// Returns `true` if `bits` decodes to a valid target and re-encodes identically.
pub fn is_canonical_compact_target(bits: u32) -> bool {
    compact_to_target(bits).is_some_and(|target| target_to_compact(target) == bits)
}

/// Computes the superblock [`BlockLevel`] from a PoW value's leading zero bits,
/// capped at `max_block_level`.
pub fn calc_level_from_pow(pow_value: U256, max_block_level: BlockLevel) -> BlockLevel {
    if pow_value.is_zero() {
        return max_block_level;
    }
    let mut leading_zeros = 0_u32;
    for &limb in pow_value.as_limbs().iter().rev() {
        if limb == 0 {
            leading_zeros += 64;
        } else {
            leading_zeros += limb.leading_zeros();
            break;
        }
    }
    let level = u8::try_from(leading_zeros).unwrap_or(u8::MAX);
    level.min(max_block_level)
}

/// Computes a header's superblock [`BlockLevel`] under `scratchpad`.
pub fn calc_block_level(
    header: &Header,
    scratchpad: Arc<EpochScratchpad>,
    max_block_level: BlockLevel,
) -> Result<BlockLevel, PowError> {
    let (_, pow_value) = State::with_epoch(header, scratchpad)?.check_pow(header.nonce);
    Ok(calc_level_from_pow(pow_value, max_block_level))
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::constants::BLOCK_VERSION;

    use super::*;

    #[test]
    fn compact_target_edge_cases() {
        assert_eq!(compact_to_target(0), None);
        assert_eq!(compact_to_target(0x0000_0001), None);
        assert_eq!(compact_to_target(0x0100_0001), None);
        assert_eq!(compact_to_target(0x0180_0001), None);
        assert_eq!(compact_to_target(0x2101_0000), None);
        assert!(compact_to_target(0x207f_ffff).is_some());
        assert_eq!(compact_to_target(0x0101_0000), Some(U256::ONE));
        assert_eq!(compact_to_target(0x0300_0001), Some(U256::ONE));
        assert_eq!(target_to_compact(U256::ONE), 0x0101_0000);
        assert!(is_canonical_compact_target(0x0101_0000));
        assert!(!is_canonical_compact_target(0x0300_0001));
        assert!(is_canonical_compact_target(0x207f_ffff));
        assert_eq!(calc_level_from_pow(U256::ZERO, 225), 225);
        assert_eq!(calc_level_from_pow(U256::ONE, 225), 225);
    }

    #[test]
    fn epoch_scratchpad_size_and_mix_sensitivity() {
        let scratchpad = EpochScratchpad::new(Hash::ZERO);
        assert_eq!(scratchpad.len_words(), EPOCH_SCRATCHPAD_WORDS);

        let a = scratchpad.mix(Hash::ZERO);
        let b = scratchpad.mix(Hash::from_u64_word(1));
        assert_ne!(a, b);
        assert_eq!(a, scratchpad.mix(Hash::ZERO));
    }

    #[test]
    fn check_pow_mines_and_verifies_with_shared_epoch_scratchpad() {
        let mut header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::ZERO]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0x207f_ffff,
            0,
            0,
            0.into(),
            0,
            Hash::ZERO,
        );
        let epoch = Arc::new(EpochScratchpad::new(Hash::ZERO));
        let state = State::with_epoch(&header, Arc::clone(&epoch)).expect("valid state");
        let valid_nonce = (0_u64..1_000)
            .find(|&n| state.check_pow(n).0)
            .expect("easy target finds nonce quickly");
        header.nonce = valid_nonce;
        header.finalize();
        assert!(
            State::with_epoch(&header, epoch)
                .expect("valid state")
                .check_pow(header.nonce)
                .0
        );
    }

    #[test]
    fn rejects_invalid_bits_and_non_power_of_two_scratchpad() {
        assert_eq!(
            EpochScratchpad::with_words(Hash::ZERO, 3),
            Err(PowError::InvalidScratchpadLength(3))
        );
        let bad_header = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![Hash::ZERO]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            1_700_000_000_000,
            0,
            0,
            0,
            0.into(),
            0,
            Hash::ZERO,
        );
        let epoch = Arc::new(EpochScratchpad::with_words(Hash::ZERO, 64).expect("pow2"));
        assert!(matches!(
            State::with_epoch(&bad_header, epoch),
            Err(PowError::InvalidCompactTarget(0))
        ));
    }
}
