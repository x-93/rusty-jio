use jio_consensusmanager::ConsensusManager;
use jio_database::KeyValueStore;
use jio_consensus_core::Hash;
use jio_rpc_core::convert::block::build_verbose_data;
use jio_rpc_core::model::RpcBlockVerboseData;

/// Builds [`RpcBlockVerboseData`] for `hash` from GhostDAG & virtual state.
pub fn build_block_verbose_data<S: KeyValueStore>(
    consensus: &ConsensusManager<S>,
    hash: Hash,
) -> Option<RpcBlockVerboseData> {
    let engine = consensus.engine();
    let gd = engine.ghostdag_data(&hash).ok().flatten()?;
    let vs = engine.get_virtual_state().ok().flatten();
    let is_chain_block = vs
        .as_ref()
        .map(|v| {
            v.ghostdag_data.selected_parent == hash
                || v.ghostdag_data.mergeset_blues.contains(&hash)
                || v.parents.contains(&hash)
        })
        .unwrap_or(false);

    let children_hashes = engine.get_children(hash).unwrap_or_default();

    Some(build_verbose_data(
        gd.selected_parent,
        children_hashes,
        gd.mergeset_blues.to_vec(),
        gd.mergeset_reds.to_vec(),
        is_chain_block,
    ))
}

/// Estimates network hashes per second from difficulty `bits` and recent header timestamps.
pub fn estimate_hashrate<S: KeyValueStore>(
    consensus: &ConsensusManager<S>,
    window_size: u32,
    start_hash: Option<Hash>,
) -> u64 {
    let engine = consensus.engine();
    let Ok(Some(vs)) = engine.get_virtual_state() else {
        return 0;
    };
    let mut cur = start_hash.unwrap_or(vs.ghostdag_data.selected_parent);
    let max_steps = window_size.clamp(2, 120);
    let mut newest_ts = 0_u64;
    let mut oldest_ts = 0_u64;
    let mut count = 0_u32;

    for _ in 0..max_steps {
        let Ok(Some(hdr)) = engine.get_header(cur) else {
            break;
        };
        if count == 0 {
            newest_ts = hdr.timestamp;
        }
        oldest_ts = hdr.timestamp;
        count += 1;
        let Some(&p) = hdr.direct_parents().first() else {
            break;
        };
        cur = p;
    }

    if count < 2 || newest_ts <= oldest_ts {
        return 0;
    }
    let elapsed_ms = newest_ts.saturating_sub(oldest_ts).max(1);
    let bps = (f64::from(count - 1) * 1000.0) / (elapsed_ms as f64);

    let exp = (vs.bits >> 24) & 0xff;
    let mant = (vs.bits & 0x007f_ffff).max(1);
    let diff = (0x7f_ffff_u32 as f64 / mant as f64) * 256_f64.powi(0x20_i32 - exp as i32);
    (bps * diff.max(1.0) * 1000.0).round() as u64
}
