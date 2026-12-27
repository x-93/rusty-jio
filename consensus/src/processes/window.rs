//! Sliding block window collection for DAA and past-median-time calculation.

use std::collections::{HashMap, HashSet, VecDeque};

use jio_consensus_core::config::params::Params;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;
use jio_math::Uint256;

use crate::model::stores::ghostdag::DbGhostdagStore;
use crate::model::stores::headers::DbHeadersStore;
use crate::processes::difficulty::calc_next_difficulty_bits;
use crate::processes::past_median_time::calc_past_median_time;

/// Computes `(expected_bits, past_median_time_ms)` from the DAG window ending at `selected_parent`.
pub fn compute_window_state<S: KeyValueStore>(
    headers: &DbHeadersStore<S>,
    ghostdag: &DbGhostdagStore<S>,
    params: &Params,
    selected_parent: Hash,
    selected_parent_daa_score: u64,
    fallback_bits: u32,
) -> Result<(u32, u64), DbError> {
    let pmt_len = params
        .past_median_time_window_size(selected_parent_daa_score)
        .max(1);
    let daa_len = params
        .difficulty_window_size(selected_parent_daa_score)
        .max(1);

    let samples =
        collect_dag_daa_and_pmt_windows(headers, ghostdag, selected_parent, daa_len, pmt_len)?;

    let past_median_time =
        calc_past_median_time(&samples.pmt_timestamps, params.genesis.timestamp);

    let daa_count = samples
        .daa_timestamps
        .len()
        .min(samples.daa_targets.len())
        .min(daa_len);
    let next_bits = if daa_count >= 2 {
        calc_next_difficulty_bits(
            &samples.daa_timestamps[..daa_count],
            &samples.daa_targets[..daa_count],
            params.target_time_per_block,
            params.max_difficulty_target,
        )
        .unwrap_or(fallback_bits)
    } else {
        fallback_bits
    };

    Ok((next_bits, past_median_time))
}

/// Collects up to `window_size` headers walking backward along `selected_parent` from `tip`,
/// using compact header metadata to avoid deserializing `parents_by_level`.
pub fn collect_selected_chain_window<S: KeyValueStore>(
    headers: &DbHeadersStore<S>,
    ghostdag: &DbGhostdagStore<S>,
    tip: Hash,
    window_size: usize,
) -> Result<Vec<(Hash, u64, u64)>, DbError> {
    let mut out = Vec::with_capacity(window_size);
    let mut current = tip;
    let mut seen = HashSet::with_capacity(window_size);
    while out.len() < window_size && current != Hash::ZERO && seen.insert(current) {
        let Some(compact) = headers.get_compact(current)? else {
            break;
        };
        out.push((current, compact.timestamp, u64::from(compact.bits)));
        let Some(gd) = ghostdag.get(current)? else {
            break;
        };
        current = gd.selected_parent;
    }
    Ok(out)
}

/// Collected BlockDAG DAA window and selected-chain past-median-time samples.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WindowSamples {
    /// Timestamps of blocks in the DAA window.
    pub daa_timestamps: Vec<u64>,
    /// Decoded PoW targets of blocks in the DAA window.
    pub daa_targets: Vec<Uint256>,
    /// Timestamps along the selected-parent chain for past-median-time.
    pub pmt_timestamps: Vec<u64>,
}

/// Bounded FIFO memoization cache for [`WindowSamples`], eliminating redundant
/// ancestor window traversals across sibling parents sharing a selected chain.
#[derive(Debug, Clone)]
pub struct WindowMemo {
    max_entries: usize,
    entries: HashMap<(Hash, usize, usize), WindowSamples>,
    order: VecDeque<(Hash, usize, usize)>,
}

impl WindowMemo {
    /// Creates a bounded [`WindowMemo`] retaining at most `max_entries` windows.
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: HashMap::with_capacity(max_entries.min(256)),
            order: VecDeque::with_capacity(max_entries.min(256)),
        }
    }

    /// Returns a cached [`WindowSamples`] for `(tip, daa_window_size, pmt_window_size)`.
    pub fn get(&self, tip: Hash, daa_window_size: usize, pmt_window_size: usize) -> Option<&WindowSamples> {
        self.entries.get(&(tip, daa_window_size, pmt_window_size))
    }

    /// Inserts `samples` into the cache, evicting the oldest entry if full.
    pub fn insert(
        &mut self,
        tip: Hash,
        daa_window_size: usize,
        pmt_window_size: usize,
        samples: WindowSamples,
    ) {
        if self.max_entries == 0 {
            return;
        }
        let key = (tip, daa_window_size, pmt_window_size);
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.entries.entry(key) {
            e.insert(samples);
            return;
        }
        while self.order.len() >= self.max_entries {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            }
        }
        self.order.push_back(key);
        self.entries.insert(key, samples);
    }

    /// Returns the number of cached windows.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no windows are cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Computes the median timestamp (ms) in-place in average $O(n)$ time with zero heap
/// allocation using `select_nth_unstable`, falling back to `fallback_ms` if empty.
pub fn calc_median_in_place(timestamps: &mut [u64], fallback_ms: u64) -> u64 {
    if timestamps.is_empty() {
        return fallback_ms;
    }
    let mid = timestamps.len() / 2;
    let (_, median, _) = timestamps.select_nth_unstable(mid);
    *median
}

/// Collects up to `daa_window_size` BlockDAG blocks (timestamps and decoded targets)
/// by walking `selected_parent` and including each block's GHOSTDAG mergeset (`blues` + `reds`),
/// and up to `pmt_window_size` selected-chain timestamps for past-median-time.
///
/// Uses compact header reads (`get_compact`) to avoid deserializing `parents_by_level`
/// and guards against duplicate blocks and cycles deterministically.
pub fn collect_dag_daa_and_pmt_windows<S: KeyValueStore>(
    headers: &DbHeadersStore<S>,
    ghostdag: &DbGhostdagStore<S>,
    tip: Hash,
    daa_window_size: usize,
    pmt_window_size: usize,
) -> Result<WindowSamples, DbError> {
    let mut daa_timestamps = Vec::with_capacity(daa_window_size);
    let mut daa_targets = Vec::with_capacity(daa_window_size);
    let mut pmt_timestamps = Vec::with_capacity(pmt_window_size);
    let mut seen_daa = HashSet::with_capacity(daa_window_size);
    let mut seen_chain = HashSet::with_capacity(daa_window_size.max(pmt_window_size));

    let mut current = tip;
    while current != Hash::ZERO
        && seen_chain.insert(current)
        && (daa_timestamps.len() < daa_window_size || pmt_timestamps.len() < pmt_window_size)
    {
        let Some(compact) = headers.get_compact(current)? else {
            break;
        };
        if pmt_timestamps.len() < pmt_window_size {
            pmt_timestamps.push(compact.timestamp);
        }
        if daa_timestamps.len() < daa_window_size && seen_daa.insert(current) {
            push_header_sample(
                &mut daa_timestamps,
                &mut daa_targets,
                compact.timestamp,
                compact.bits,
            );
        }

        let Some(gd) = ghostdag.get(current)? else {
            // Fall back to full header only when ghostdag metadata is absent.
            let Some(hdr) = headers.get_header(current)? else {
                break;
            };
            current = hdr.direct_parents().first().copied().unwrap_or(Hash::ZERO);
            continue;
        };

        if daa_timestamps.len() < daa_window_size {
            for &block_hash in gd.mergeset_blues.iter().chain(gd.mergeset_reds.iter()) {
                if daa_timestamps.len() >= daa_window_size {
                    break;
                }
                if block_hash == current || !seen_daa.insert(block_hash) {
                    continue;
                }
                if let Some(m_compact) = headers.get_compact(block_hash)? {
                    push_header_sample(
                        &mut daa_timestamps,
                        &mut daa_targets,
                        m_compact.timestamp,
                        m_compact.bits,
                    );
                }
            }
        }

        current = gd.selected_parent;
    }

    Ok(WindowSamples {
        daa_timestamps,
        daa_targets,
        pmt_timestamps,
    })
}

/// Cached variant of [`collect_dag_daa_and_pmt_windows`] backed by a caller-owned
/// bounded [`WindowMemo`] (zero internal mutexes).
pub fn collect_dag_daa_and_pmt_windows_cached<S: KeyValueStore>(
    headers: &DbHeadersStore<S>,
    ghostdag: &DbGhostdagStore<S>,
    memo: &mut WindowMemo,
    tip: Hash,
    daa_window_size: usize,
    pmt_window_size: usize,
) -> Result<WindowSamples, DbError> {
    if let Some(cached) = memo.get(tip, daa_window_size, pmt_window_size) {
        return Ok(cached.clone());
    }
    let samples = collect_dag_daa_and_pmt_windows(
        headers,
        ghostdag,
        tip,
        daa_window_size,
        pmt_window_size,
    )?;
    memo.insert(tip, daa_window_size, pmt_window_size, samples.clone());
    Ok(samples)
}

fn push_header_sample(
    timestamps: &mut Vec<u64>,
    targets: &mut Vec<Uint256>,
    timestamp: u64,
    bits: u32,
) {
    let exponent = bits >> 24;
    let sign_clear = (bits & 0x0080_0000) == 0;
    if exponent <= 32 && sign_clear {
        let target = Uint256::from_compact_target_bits(bits);
        if !target.is_zero() {
            timestamps.push(timestamp);
            targets.push(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use jio_consensus_core::config::params::MAINNET_PARAMS;
    use jio_consensus_core::constants::BLOCK_VERSION;
    use jio_consensus_core::header::Header;
    use jio_database::MemoryStore;

    use super::*;
    use crate::consensus::ConsensusEngine;
    use crate::model::stores::ghostdag::GhostdagData;

    fn insert_hdr(
        engine: &ConsensusEngine<MemoryStore>,
        word: u64,
        ts: u64,
        bits: u32,
        selected_parent: Hash,
        mergeset_blues: Vec<Hash>,
        mergeset_reds: Vec<Hash>,
    ) -> Hash {
        let hash = Hash::from_u64_word(word);
        let mut hdr = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![selected_parent]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            ts,
            bits,
            0,
            0,
            0.into(),
            0,
            Hash::ZERO,
        );
        hdr.hash = hash;
        engine.storage().headers.insert(&hdr).expect("insert hdr");
        engine
            .storage()
            .ghostdag
            .insert(
                hash,
                &GhostdagData {
                    selected_parent,
                    mergeset_blues: Arc::new(mergeset_blues),
                    mergeset_reds: Arc::new(mergeset_reds),
                    ..GhostdagData::default()
                },
            )
            .expect("insert gd");
        hash
    }

    #[test]
    fn window_deduplicates_mergeset_and_preserves_canonical_order() {
        let engine = ConsensusEngine::new(MAINNET_PARAMS, MemoryStore::new()).expect("engine");
        let b1 = insert_hdr(&engine, 1, 100, 0x207f_ffff, Hash::ZERO, vec![], vec![]);
        let b2 = insert_hdr(&engine, 2, 200, 0x207f_ffff, b1, vec![b1], vec![]);
        // Invalid negative-sign compact target must be excluded safely.
        let b_bad = insert_hdr(&engine, 9, 999, 0x1d80_0001, b1, vec![b1], vec![]);
        // b3 merges b2, b_bad, duplicate b1, and itself.
        let b3 = insert_hdr(
            &engine,
            3,
            300,
            0x207f_ffff,
            b2,
            vec![b2, b3_placeholder()],
            vec![b1, b_bad, b1],
        );
        let _ = b3;

        let mut memo = WindowMemo::new(2);
        let samples = collect_dag_daa_and_pmt_windows_cached(
            &engine.storage().headers,
            &engine.storage().ghostdag,
            &mut memo,
            b3,
            10,
            2,
        )
        .expect("window");

        // Canonical order: b3 (300), b2 (200), b1 (100); b_bad excluded; b1/b2 deduped.
        assert_eq!(samples.daa_timestamps, vec![300, 200, 100]);
        assert_eq!(samples.daa_targets.len(), 3);
        // Selected-chain PMT limited to 2: [b3, b2].
        assert_eq!(samples.pmt_timestamps, vec![300, 200]);
        assert_eq!(memo.len(), 1);

        // Cache hit returns identical result.
        let cached = collect_dag_daa_and_pmt_windows_cached(
            &engine.storage().headers,
            &engine.storage().ghostdag,
            &mut memo,
            b3,
            10,
            2,
        )
        .expect("cached");
        assert_eq!(cached, samples);

        // Bounded eviction keeps memo.len() <= max_entries.
        let _ = collect_dag_daa_and_pmt_windows_cached(
            &engine.storage().headers,
            &engine.storage().ghostdag,
            &mut memo,
            b2,
            10,
            2,
        )
        .expect("b2");
        let _ = collect_dag_daa_and_pmt_windows_cached(
            &engine.storage().headers,
            &engine.storage().ghostdag,
            &mut memo,
            b1,
            10,
            2,
        )
        .expect("b1");
        assert_eq!(memo.len(), 2);
    }

    fn b3_placeholder() -> Hash {
        Hash::from_u64_word(3)
    }

    #[test]
    fn calc_median_in_place_matches_expected() {
        let mut ts = [500, 100, 400, 200, 300];
        assert_eq!(calc_median_in_place(&mut ts, 42), 300);
        let mut empty: [u64; 0] = [];
        assert_eq!(calc_median_in_place(&mut empty, 42), 42);
    }
}
