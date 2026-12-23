//! Sliding block window collection for DAA and past-median-time calculation.

use std::collections::HashSet;

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;
use jio_math::Uint256;

use crate::model::stores::ghostdag::DbGhostdagStore;
use crate::model::stores::headers::DbHeadersStore;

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
