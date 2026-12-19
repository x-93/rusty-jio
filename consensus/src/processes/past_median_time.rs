//! Past median time calculation over a block's timestamp window.

/// Computes the median timestamp (ms) over `window_timestamps_ms`,
/// falling back to `genesis_timestamp_ms` if the window is empty.
pub fn calc_past_median_time(window_timestamps_ms: &[u64], genesis_timestamp_ms: u64) -> u64 {
    if window_timestamps_ms.is_empty() {
        return genesis_timestamp_ms;
    }
    let mut sorted = window_timestamps_ms.to_vec();
    sorted.sort_unstable();
    sorted[sorted.len() / 2]
}
