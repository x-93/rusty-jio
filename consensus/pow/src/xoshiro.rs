//! Xoshiro256++ deterministic PRNG for PoW matrix generation.

/// Minimal `xoshiro256++` PRNG state hardened against the all-zero fixed-point trap.
#[derive(Debug, Clone)]
pub struct XoShiRo256PlusPlus {
    s: [u64; 4],
}

impl XoShiRo256PlusPlus {
    /// Seeds the generator from 32 bytes.
    ///
    /// If all four 64-bit limbs are zero (the absorbing fixed point of `xoshiro256`),
    /// derives a non-zero initial state via SplitMix64 to prevent degenerate all-zero output.
    pub fn new(seed: [u8; 32]) -> Self {
        let mut s = [0_u64; 4];
        for (i, limb) in s.iter_mut().enumerate() {
            let mut buf = [0_u8; 8];
            buf.copy_from_slice(&seed[i * 8..(i + 1) * 8]);
            *limb = u64::from_le_bytes(buf);
        }
        if s == [0_u64; 4] {
            let mut sm = 0x9e37_79b9_7f4a_7c15_u64;
            for limb in &mut s {
                *limb = splitmix64(&mut sm);
            }
        }
        Self { s }
    }

    /// Advances state and returns the next `u64`.
    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[0]
            .wrapping_add(self.s[3])
            .rotate_left(23)
            .wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_seed_does_not_trap_prng() {
        let mut rng = XoShiRo256PlusPlus::new([0_u8; 32]);
        let outputs = [rng.next_u64(), rng.next_u64(), rng.next_u64()];
        assert!(outputs.iter().any(|&v| v != 0));
    }
}
