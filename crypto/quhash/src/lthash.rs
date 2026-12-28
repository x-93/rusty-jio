//! Post-quantum order-independent lattice-based homomorphic multiset hash (`LtHash`).
//!
//! Implements the Bellare-Micciancio / Lewi-Kim-Bonneau `LtHash16` construction over
//! `1024` lanes of little-endian `u16` values (`2048` bytes total per state), expanded
//! via domain-separated BLAKE3 XOF (`"rusty-jio.utxo.lthash.v1"`).
//!
//! Properties:
//! - $O(1)$ per insertion (`add_bytes`) and deletion (`remove_bytes`), zero heap allocations.
//! - Commutative, associative, and exactly invertible modulo $2^{16}$ per lane.
//! - Pure hash-based / lattice-homomorphic construction (no discrete-log assumptions).

use std::array::TryFromSliceError;

use jio_hashes::blake3;

/// Number of `u16` lanes in an [`LtHash`] state.
pub const LTHASH_LANES: usize = 1024;

/// Canonical serialized byte length of an [`LtHash`] state (`1024 * 2 = 2048` bytes).
pub const LTHASH_BYTES: usize = LTHASH_LANES * 2;

/// BLAKE3 `derive_key` domain separation context for element expansion.
const LTHASH_DOMAIN: &str = "rusty-jio.utxo.lthash.v1";

/// Commutative, associative, invertible multiset hash state (`1024 × u16`, 2048 bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LtHash {
    lanes: [u16; LTHASH_LANES],
}

impl Default for LtHash {
    fn default() -> Self {
        Self::new()
    }
}

impl LtHash {
    /// Creates the empty identity [`LtHash`] state (all lanes zero).
    pub const fn new() -> Self {
        Self {
            lanes: [0u16; LTHASH_LANES],
        }
    }

    /// Expands `item` into `LTHASH_BYTES` of domain-separated BLAKE3 XOF output.
    fn expand(item: &[u8]) -> [u8; LTHASH_BYTES] {
        let mut hasher = blake3::Hasher::new_derive_key(LTHASH_DOMAIN);
        hasher.update(item);
        let mut out = [0u8; LTHASH_BYTES];
        hasher.finalize_xof().fill(&mut out);
        out
    }

    /// Adds `item` into the multiset state in $O(1)$ time (wrapping add mod $2^{16}$ per lane).
    pub fn add_bytes(&mut self, item: &[u8]) {
        let expanded = Self::expand(item);
        for (lane, chunk) in self.lanes.iter_mut().zip(expanded.chunks_exact(2)) {
            let delta = u16::from_le_bytes([chunk[0], chunk[1]]);
            *lane = lane.wrapping_add(delta);
        }
    }

    /// Removes `item` from the multiset state in $O(1)$ time (wrapping sub mod $2^{16}$ per lane).
    pub fn remove_bytes(&mut self, item: &[u8]) {
        let expanded = Self::expand(item);
        for (lane, chunk) in self.lanes.iter_mut().zip(expanded.chunks_exact(2)) {
            let delta = u16::from_le_bytes([chunk[0], chunk[1]]);
            *lane = lane.wrapping_sub(delta);
        }
    }

    /// Merges another [`LtHash`] state into `self` lane-wise (wrapping add mod $2^{16}$).
    pub fn merge(&mut self, other: &Self) {
        for (lane, &rhs) in self.lanes.iter_mut().zip(other.lanes.iter()) {
            *lane = lane.wrapping_add(rhs);
        }
    }

    /// Serializes the state to canonical little-endian lane bytes (`2048` bytes).
    pub fn to_bytes(&self) -> [u8; LTHASH_BYTES] {
        let mut out = [0u8; LTHASH_BYTES];
        for (chunk, &lane) in out.chunks_exact_mut(2).zip(self.lanes.iter()) {
            chunk.copy_from_slice(&lane.to_le_bytes());
        }
        out
    }

    /// Reconstructs an [`LtHash`] state from canonical little-endian lane bytes.
    pub fn from_bytes(bytes: &[u8; LTHASH_BYTES]) -> Self {
        let mut lanes = [0u16; LTHASH_LANES];
        for (lane, chunk) in lanes.iter_mut().zip(bytes.chunks_exact(2)) {
            *lane = u16::from_le_bytes([chunk[0], chunk[1]]);
        }
        Self { lanes }
    }

    /// Fallibly reconstructs an [`LtHash`] state from a byte slice of length [`LTHASH_BYTES`].
    pub fn try_from_slice(bytes: &[u8]) -> Result<Self, TryFromSliceError> {
        let arr: &[u8; LTHASH_BYTES] = bytes.try_into()?;
        Ok(Self::from_bytes(arr))
    }

    /// Computes the BLAKE3-256 digest over the canonical little-endian lane bytes.
    pub fn digest(&self) -> [u8; 32] {
        *blake3::hash(&self.to_bytes()).as_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_state_and_bytes_roundtrip() {
        let empty = LtHash::new();
        assert_eq!(empty.to_bytes(), [0u8; LTHASH_BYTES]);
        assert_eq!(LtHash::default(), empty);
        assert_eq!(
            empty.digest(),
            *blake3::hash(&[0u8; LTHASH_BYTES]).as_bytes()
        );
        assert!(LtHash::try_from_slice(&[0u8; LTHASH_BYTES - 1]).is_err());
        assert!(LtHash::try_from_slice(&[0u8; LTHASH_BYTES + 1]).is_err());

        let mut h = LtHash::new();
        h.add_bytes(b"utxo-alpha");
        h.add_bytes(b"utxo-beta");
        let encoded = h.to_bytes();
        assert_eq!(LtHash::from_bytes(&encoded), h);
        assert_eq!(LtHash::try_from_slice(&encoded).unwrap(), h);
        assert_eq!(LtHash::from_bytes(&encoded).digest(), h.digest());
    }

    #[test]
    fn commutativity_across_permutations() {
        let items: [&[u8]; 4] = [b"tx1:0", b"tx2:1", b"tx3:0", b"tx4:2"];
        let orders: [[usize; 4]; 6] = [
            [0, 1, 2, 3],
            [3, 2, 1, 0],
            [2, 0, 3, 1],
            [1, 3, 0, 2],
            [0, 3, 1, 2],
            [2, 3, 0, 1],
        ];

        let mut reference = LtHash::new();
        for &idx in &orders[0] {
            reference.add_bytes(items[idx]);
        }

        for order in &orders[1..] {
            let mut candidate = LtHash::new();
            for &idx in order {
                candidate.add_bytes(items[idx]);
            }
            assert_eq!(candidate, reference);
            assert_eq!(candidate.digest(), reference.digest());
        }
    }

    #[test]
    fn exact_invertibility_and_underflow_wraparound() {
        let mut h = LtHash::new();
        // Removing before adding wraps cleanly modulo 2^16, then adding restores exact identity.
        h.remove_bytes(b"underflow-item");
        assert_ne!(h, LtHash::new());
        h.add_bytes(b"underflow-item");
        assert_eq!(h, LtHash::new());

        // Duplicate add/remove tracks multiplicity accurately.
        h.add_bytes(b"dup");
        h.add_bytes(b"dup");
        h.add_bytes(b"other");
        h.remove_bytes(b"dup");
        assert_ne!(h, {
            let mut only_other = LtHash::new();
            only_other.add_bytes(b"other");
            only_other
        });
        h.remove_bytes(b"dup");
        let mut expected = LtHash::new();
        expected.add_bytes(b"other");
        assert_eq!(h, expected);
        h.remove_bytes(b"other");
        assert_eq!(h, LtHash::new());
    }

    #[test]
    fn merge_associativity_and_commutativity() {
        let mut a = LtHash::new();
        a.add_bytes(b"a1");
        a.add_bytes(b"a2");

        let mut b = LtHash::new();
        b.add_bytes(b"b1");
        b.remove_bytes(b"a2");

        let mut c = LtHash::new();
        c.add_bytes(b"c1");

        // (a + b) + c
        let mut left = a.clone();
        left.merge(&b);
        left.merge(&c);

        // a + (b + c)
        let mut bc = b.clone();
        bc.merge(&c);
        let mut right = a.clone();
        right.merge(&bc);

        // (c + a) + b
        let mut reordered = c.clone();
        reordered.merge(&a);
        reordered.merge(&b);

        assert_eq!(left, right);
        assert_eq!(left, reordered);
        assert_eq!(left.digest(), right.digest());

        // Should match adding a1, b1, c1 directly (a2 cancelled out by b).
        let mut direct = LtHash::new();
        direct.add_bytes(b"a1");
        direct.add_bytes(b"b1");
        direct.add_bytes(b"c1");
        assert_eq!(left, direct);
    }
}
