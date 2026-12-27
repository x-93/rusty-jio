//! Sliding block window collection for DAA and past-median-time calculation.

use std::collections::HashSet;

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

/// Collects up to `window_size` headers walking backward along `selected_parent` from `tip`.
pub fn collect_selected_chain_window<S: KeyValueStore>(
    headers: &DbHeadersStore<S>,
    ghostdag: &DbGhostdagStore<S>,
    tip: Hash,
    window_size: usize,
) -> Result<Vec<(Hash, u64, u64)>, DbError> {
    let mut out = Vec::with_capacity(window_size);
    let mut current = tip;
    while out.len() < window_size && current != Hash::ZERO {
        let Some(hdr) = headers.get_header(current)? else {
            break;
        };
        out.push((current, hdr.timestamp, hdr.bits as u64));
        let Some(gd) = ghostdag.get(current)? else {
            break;
        };
        current = gd.selected_parent;
    }
    Ok(out)
}

/// Collected BlockDAG DAA window and selected-chain past-median-time samples.
#[derive(Debug, Default, Clone)]
pub struct WindowSamples {
    /// Timestamps of blocks in the DAA window.
    pub daa_timestamps: Vec<u64>,
    /// Decoded PoW targets of blocks in the DAA window.
    pub daa_targets: Vec<Uint256>,
    /// Timestamps along the selected-parent chain for past-median-time.
    pub pmt_timestamps: Vec<u64>,
}

/// Collects up to `daa_window_size` BlockDAG blocks (timestamps and decoded targets)
/// by walking `selected_parent` and including each block's GHOSTDAG mergeset (`blues` + `reds`),
/// and up to `pmt_window_size` selected-chain timestamps for past-median-time.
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
    let mut seen = HashSet::with_capacity(daa_window_size);

    let mut current = tip;
    while current != Hash::ZERO
        && (daa_timestamps.len() < daa_window_size || pmt_timestamps.len() < pmt_window_size)
    {
        let Some(hdr) = headers.get_header(current)? else {
            break;
        };
        if pmt_timestamps.len() < pmt_window_size {
            pmt_timestamps.push(hdr.timestamp);
        }
        if daa_timestamps.len() < daa_window_size && seen.insert(current) {
            push_header_sample(&mut daa_timestamps, &mut daa_targets, hdr.timestamp, hdr.bits);
        }

        let Some(gd) = ghostdag.get(current)? else {
            current = hdr.direct_parents().first().copied().unwrap_or(Hash::ZERO);
            continue;
        };

        if daa_timestamps.len() < daa_window_size {
            for &block_hash in gd.mergeset_blues.iter().chain(gd.mergeset_reds.iter()) {
                if daa_timestamps.len() >= daa_window_size {
                    break;
                }
                if block_hash == current || !seen.insert(block_hash) {
                    continue;
                }
                if let Some(m_hdr) = headers.get_header(block_hash)? {
                    push_header_sample(
                        &mut daa_timestamps,
                        &mut daa_targets,
                        m_hdr.timestamp,
                        m_hdr.bits,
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

fn push_header_sample(
    timestamps: &mut Vec<u64>,
    targets: &mut Vec<Uint256>,
    timestamp: u64,
    bits: u32,
) {
    if (bits >> 24) <= 32 {
        let target = Uint256::from_compact_target_bits(bits);
        if !target.is_zero() {
            timestamps.push(timestamp);
            targets.push(target);
        }
    }
}
