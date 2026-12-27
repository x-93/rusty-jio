//! Multi-level superblock parent list construction (NiPoPoW / pruning-proof semantics).

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use jio_consensus_core::header::Header;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, calc_block_level};

/// Builds `parents_by_level` for a new block referencing `direct_parents`.
///
/// Preserves the legacy single-header signature while delegating superblock level
/// construction to [`build_parents_by_level_multi`]. Level 0 preserves the caller's
/// direct-parent order (deduplicated); levels `1..max_levels` are sorted and deduplicated.
pub fn build_parents_by_level(
    direct_parents: Vec<Hash>,
    selected_parent_header: Option<&Header>,
    scratchpad: Option<Arc<EpochScratchpad>>,
    max_levels: usize,
) -> Vec<Vec<Hash>> {
    if max_levels == 0 || direct_parents.is_empty() {
        return Vec::new();
    }

    let mut seen_l0 = HashSet::with_capacity(direct_parents.len());
    let dedup_l0: Vec<Hash> = direct_parents
        .into_iter()
        .filter(|&h| seen_l0.insert(h))
        .collect();

    let Some(sp_header) = selected_parent_header else {
        return vec![dedup_l0];
    };

    let mut levels = build_parents_by_level_multi(
        &dedup_l0,
        std::slice::from_ref(&sp_header),
        scratchpad,
        max_levels,
    );
    if let Some(level0) = levels.first_mut() {
        *level0 = dedup_l0;
    }
    levels
}

/// Builds deterministic, deduplicated multi-parent superblock `parents_by_level`
/// across **all** direct `parent_headers` (matching Kaspa NiPoPoW / pruning-proof rules).
///
/// Computes each parent's block level once using `scratchpad`, then for every level
/// `1..max_levels` forms the sorted union of:
/// - each parent whose own `block_level >= level`, and
/// - `parent.parents_by_level[level]` for each parent whose `block_level < level`.
///
/// Level 0 is also sorted and deduplicated so the output is completely independent
/// of input parent ordering.
pub fn build_parents_by_level_multi(
    direct_parents: &[Hash],
    parent_headers: &[&Header],
    scratchpad: Option<Arc<EpochScratchpad>>,
    max_levels: usize,
) -> Vec<Vec<Hash>> {
    if max_levels == 0 || direct_parents.is_empty() {
        return Vec::new();
    }

    let Some(pad) = scratchpad else {
        let sorted_l0: Vec<Hash> = direct_parents
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        return vec![sorted_l0];
    };

    let max_level_cap = u8::try_from(max_levels.saturating_sub(1)).unwrap_or(u8::MAX);
    let mut parents_with_levels = Vec::with_capacity(parent_headers.len());
    for &hdr in parent_headers {
        let lvl = calc_block_level(hdr, Arc::clone(&pad), max_level_cap).unwrap_or(0);
        parents_with_levels.push((hdr, lvl));
    }
    build_parents_by_level_with_levels(direct_parents, &parents_with_levels, max_levels)
}

/// Builds deterministic, deduplicated multi-parent superblock `parents_by_level`
/// using precomputed `(parent_header, block_level)` pairs.
///
/// Every level `0..levels.len()` is strictly sorted and deduplicated; trailing empty
/// superblock levels are omitted.
pub fn build_parents_by_level_with_levels(
    direct_parents: &[Hash],
    parents: &[(&Header, u8)],
    max_levels: usize,
) -> Vec<Vec<Hash>> {
    if max_levels == 0 || direct_parents.is_empty() {
        return Vec::new();
    }

    let mut levels = Vec::with_capacity(max_levels);
    let level0: Vec<Hash> = direct_parents
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    levels.push(level0);

    if parents.is_empty() {
        return levels;
    }

    // Deduplicate parents by hash, retaining the first supplied entry if duplicated.
    let mut seen_parents: HashSet<Hash> = HashSet::with_capacity(parents.len());
    let mut unique_parents: Vec<(&Header, usize)> = Vec::with_capacity(parents.len());
    for &(hdr, lvl) in parents {
        if seen_parents.insert(hdr.hash) {
            unique_parents.push((hdr, usize::from(lvl)));
        }
    }

    for level in 1..max_levels {
        let mut level_set: BTreeSet<Hash> = BTreeSet::new();
        for &(hdr, parent_level) in &unique_parents {
            if level <= parent_level {
                level_set.insert(hdr.hash);
            } else if let Some(inherited) = hdr.parents_by_level.get(level) {
                for &h in inherited {
                    level_set.insert(h);
                }
            }
        }
        if level_set.is_empty() {
            break;
        }
        levels.push(level_set.into_iter().collect());
    }

    levels
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::constants::BLOCK_VERSION;

    use super::*;

    fn mk_header(hash_word: u64, parents_by_level: Vec<Vec<Hash>>) -> Header {
        let mut hdr = Header::new_finalized(
            BLOCK_VERSION,
            parents_by_level,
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
        hdr.hash = Hash::from_u64_word(hash_word);
        hdr
    }

    #[test]
    fn diamond_multi_parent_superblock_union_is_exact_and_order_independent() {
        // Shared ancestor A (level 3)
        let a = Hash::from_u64_word(10);
        // Ancestor B (level 2)
        let b = Hash::from_u64_word(20);
        // Ancestor C (level 2)
        let c = Hash::from_u64_word(30);
        // Direct parent P1 (level 1): inherits [A, B] at level 2 and [A] at level 3.
        let p1 = mk_header(
            100,
            vec![vec![b], vec![b], vec![a, b], vec![a]],
        );
        // Direct parent P2 (level 0): inherits [C] at level 1, [A, C] at level 2, [A] at level 3.
        let p2 = mk_header(
            200,
            vec![vec![c], vec![c], vec![a, c], vec![a]],
        );
        // Direct parent P3 (level 2): promoted directly into levels 1 and 2; inherits [A] at level 3.
        let p3 = mk_header(
            300,
            vec![vec![a], vec![a], vec![a], vec![a]],
        );

        let levels_fwd = build_parents_by_level_with_levels(
            &[p1.hash, p2.hash, p3.hash, p1.hash], // includes duplicate
            &[(&p1, 1), (&p2, 0), (&p3, 2)],
            6,
        );
        let levels_rev = build_parents_by_level_with_levels(
            &[p3.hash, p2.hash, p1.hash],
            &[(&p3, 2), (&p2, 0), (&p1, 1)],
            6,
        );

        let sorted = |mut v: Vec<Hash>| {
            v.sort();
            v
        };
        assert_eq!(levels_fwd, levels_rev);
        assert_eq!(levels_fwd.len(), 4);
        // Level 0: sorted deduped direct parents (`Hash` byte-order `Ord`).
        assert_eq!(levels_fwd[0], sorted(vec![p1.hash, p2.hash, p3.hash]));
        // Level 1: P1 (lvl 1), C (inherited from P2 lvl 0), P3 (lvl 2).
        assert_eq!(levels_fwd[1], sorted(vec![c, p1.hash, p3.hash]));
        // Level 2: A, B (from P1), A, C (from P2), P3 (lvl 2) -> deduped & sorted.
        assert_eq!(levels_fwd[2], sorted(vec![a, b, c, p3.hash]));
        // Level 3: A (inherited from all three).
        assert_eq!(levels_fwd[3], vec![a]);
    }

    #[test]
    fn handles_zero_max_levels_and_empty_parents() {
        let p1 = mk_header(1, vec![]);
        assert!(build_parents_by_level_with_levels(&[], &[(&p1, 2)], 4).is_empty());
        assert!(build_parents_by_level_with_levels(&[p1.hash], &[(&p1, 2)], 0).is_empty());
        assert_eq!(
            build_parents_by_level(vec![p1.hash], None, None, 4),
            vec![vec![p1.hash]]
        );
    }
}
