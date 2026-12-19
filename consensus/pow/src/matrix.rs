//! Full-rank 64x64 HeavyHash matrix generation and matrix-vector mixing.

use std::fmt;

use jio_hashes::Hash;
use jio_hashes::pow_hashers::heavy_hash as finalize_heavy_hash;

use crate::xoshiro::XoShiRo256PlusPlus;

/// Dimension of the HeavyHash square matrix.
pub const MATRIX_SIZE: usize = 64;

/// Maximum attempts to sample a full-rank matrix before failing.
const MAX_MATRIX_ATTEMPTS: usize = 10_000;

/// Mersenne prime modulus `2^31 - 1` for deterministic integer rank verification.
const RANK_MODULUS: u64 = 2_147_483_647;

/// Errors raised during PoW matrix generation or state initialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PowError {
    /// Failed to sample a full-rank 64x64 matrix within bounded attempts.
    MatrixRankExhausted,
    /// Compact `bits` target encoding is invalid or overflows 256 bits.
    InvalidCompactTarget(u32),
    /// Scratchpad word length must be a non-zero power of two.
    InvalidScratchpadLength(usize),
}

impl fmt::Display for PowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MatrixRankExhausted => {
                f.write_str("failed to generate a full-rank 64x64 HeavyHash matrix")
            }
            Self::InvalidCompactTarget(bits) => {
                write!(f, "invalid compact difficulty target bits: {bits:#010x}")
            }
            Self::InvalidScratchpadLength(len) => {
                write!(f, "scratchpad length {len} must be a non-zero power of two")
            }
        }
    }
}

impl std::error::Error for PowError {}

/// 64x64 HeavyHash matrix of 4-bit coefficients (`0..16`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matrix(pub [[u16; MATRIX_SIZE]; MATRIX_SIZE]);

impl Matrix {
    /// Generates a deterministic full-rank (`rank == 64`) matrix from `seed`.
    pub fn try_generate(seed: [u8; 32]) -> Result<Self, PowError> {
        let mut rng = XoShiRo256PlusPlus::new(seed);
        for _ in 0..MAX_MATRIX_ATTEMPTS {
            let mat = Self::sample_candidate(&mut rng);
            if mat.compute_rank() == MATRIX_SIZE {
                return Ok(mat);
            }
        }
        Err(PowError::MatrixRankExhausted)
    }

    /// Generates a deterministic full-rank (`rank == 64`) matrix from `seed`.
    ///
    /// # Panics
    /// Panics if [`MAX_MATRIX_ATTEMPTS`] consecutive matrices are rank-deficient.
    pub fn generate(seed: [u8; 32]) -> Self {
        Self::try_generate(seed).expect("uniform 4-bit 64x64 matrix samples full rank")
    }

    fn sample_candidate(rng: &mut XoShiRo256PlusPlus) -> Self {
        let mut mat = [[0_u16; MATRIX_SIZE]; MATRIX_SIZE];
        for row in &mut mat {
            for chunk in row.chunks_exact_mut(16) {
                let word = rng.next_u64();
                for (shift, cell) in chunk.iter_mut().enumerate() {
                    *cell = ((word >> (shift * 4)) & 0x0f) as u16;
                }
            }
        }
        Self(mat)
    }

    /// Returns the 64x64 identity matrix.
    pub fn identity() -> Self {
        let mut mat = [[0_u16; MATRIX_SIZE]; MATRIX_SIZE];
        for (i, row) in mat.iter_mut().enumerate() {
            row[i] = 1;
        }
        Self(mat)
    }

    /// Computes exact matrix rank via Gaussian elimination over `GF(2^31 - 1)`.
    ///
    /// Full rank over `GF(p)` guarantees a non-zero integer determinant and therefore
    /// full rank over the rationals/reals without floating-point platform drift.
    pub fn compute_rank(&self) -> usize {
        let mut work = [[0_u64; MATRIX_SIZE]; MATRIX_SIZE];
        for (dst_row, src_row) in work.iter_mut().zip(self.0.iter()) {
            for (dst, &src) in dst_row.iter_mut().zip(src_row.iter()) {
                *dst = u64::from(src) % RANK_MODULUS;
            }
        }

        let mut rank = 0_usize;
        for col in 0..MATRIX_SIZE {
            let Some(pivot) = (rank..MATRIX_SIZE).find(|&r| work[r][col] != 0) else {
                continue;
            };
            work.swap(rank, pivot);
            let inv = mod_inv(work[rank][col]);
            for r in (rank + 1)..MATRIX_SIZE {
                let factor = (work[r][col] * inv) % RANK_MODULUS;
                if factor == 0 {
                    continue;
                }
                for c in col..MATRIX_SIZE {
                    let sub = (factor * work[rank][c]) % RANK_MODULUS;
                    work[r][c] = (work[r][c] + RANK_MODULUS - sub) % RANK_MODULUS;
                }
            }
            rank += 1;
        }
        rank
    }

    /// Applies the HeavyHash matrix-vector mixing step and finalizes via `HeavyHash`.
    pub fn heavy_hash(&self, hash: Hash) -> Hash {
        let hash_bytes = hash.as_bytes();
        let mut vec = [0_u16; MATRIX_SIZE];
        for (i, &byte) in hash_bytes.iter().enumerate() {
            vec[2 * i] = u16::from(byte >> 4);
            vec[2 * i + 1] = u16::from(byte & 0x0f);
        }

        let mut product = [0_u8; 32];
        for i in 0..32 {
            let mut sum_hi = 0_u32;
            let mut sum_lo = 0_u32;
            for j in 0..MATRIX_SIZE {
                let v = u32::from(vec[j]);
                sum_hi += u32::from(self.0[2 * i][j]) * v;
                sum_lo += u32::from(self.0[2 * i + 1][j]) * v;
            }
            let hi = ((sum_hi >> 10) & 0x0f) as u8;
            let lo = ((sum_lo >> 10) & 0x0f) as u8;
            product[i] = ((hi << 4) | lo) ^ hash_bytes[i];
        }

        finalize_heavy_hash(&product)
    }
}

fn mod_inv(a: u64) -> u64 {
    mod_pow(a, RANK_MODULUS - 2)
}

fn mod_pow(mut base: u64, mut exp: u64) -> u64 {
    let mut result = 1_u64;
    base %= RANK_MODULUS;
    while exp > 0 {
        if exp & 1 == 1 {
            result = (result * base) % RANK_MODULUS;
        }
        base = (base * base) % RANK_MODULUS;
        exp >>= 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use jio_hashes::{Hasher, ProofOfWorkHash};

    use super::*;

    #[test]
    fn generated_matrices_have_full_rank_even_for_zero_seed() {
        assert_eq!(Matrix::generate([0_u8; 32]).compute_rank(), MATRIX_SIZE);
        assert_eq!(Matrix::generate([0x5a_u8; 32]).compute_rank(), MATRIX_SIZE);
    }

    #[test]
    fn rank_rejects_singular_matrices() {
        let zero = Matrix([[0_u16; MATRIX_SIZE]; MATRIX_SIZE]);
        assert_eq!(zero.compute_rank(), 0);

        let mut almost = Matrix::identity();
        almost.0[63][63] = 0;
        assert_eq!(almost.compute_rank(), 63);
    }

    #[test]
    fn heavy_hash_is_deterministic_and_non_trivial() {
        let seed = [0x42_u8; 32];
        let mat = Matrix::generate(seed);
        let stage1 = ProofOfWorkHash::hash(b"block-candidate");
        let h1 = mat.heavy_hash(stage1);
        let h2 = mat.heavy_hash(stage1);
        assert_eq!(h1, h2);
        assert_ne!(h1, stage1);
    }
}
