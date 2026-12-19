//! Domain-separated Merkle root calculation helpers for `rusty-jio`.

use jio_hashes::{Hash, HasherBase, MerkleBranchHash};

/// Computes a binary Merkle root over `leaves`, returning [`Hash::ZERO`] if empty.
///
/// Uses explicit node-arity domain separation (`0x00` for two-child internal nodes,
/// `0x01` for promoted odd nodes) to avoid odd-leaf duplication malleability (`CVE-2012-2459`).
pub fn calc_merkle_root(leaves: &[Hash]) -> Hash {
    if leaves.is_empty() {
        return Hash::ZERO;
    }
    let mut level: Vec<Hash> = leaves.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            let mut hasher = MerkleBranchHash::new();
            if pair.len() == 2 {
                hasher.update([0x00]).update(pair[0]).update(pair[1]);
            } else {
                hasher.update([0x01]).update(pair[0]);
            }
            next.push(hasher.finalize());
        }
        level = next;
    }
    level[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_leaf_promotion_prevents_duplication_collision() {
        let a = Hash::from_u64_word(1);
        let b = Hash::from_u64_word(2);
        let c = Hash::from_u64_word(3);
        assert_ne!(
            calc_merkle_root(&[a, b, c]),
            calc_merkle_root(&[a, b, c, c])
        );
    }
}
