//! Atomic performance counters and telemetry snapshot builder.

use std::sync::atomic::{AtomicU64, Ordering};

use jio_core::time::unix_now;
use jio_metrics_core::MetricsData;

/// Thread-safe atomic counters for node performance monitoring.
#[derive(Debug)]
pub struct PerfCounters {
    started_at_ms: u64,
    blocks_submitted: AtomicU64,
    transactions_submitted: AtomicU64,
}

impl Default for PerfCounters {
    fn default() -> Self {
        Self::new()
    }
}

impl PerfCounters {
    pub fn new() -> Self {
        Self {
            started_at_ms: unix_now(),
            blocks_submitted: AtomicU64::new(0),
            transactions_submitted: AtomicU64::new(0),
        }
    }

    pub fn inc_blocks(&self) {
        self.blocks_submitted.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_transactions(&self) {
        self.transactions_submitted.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(
        &self,
        mempool_size: u64,
        peer_count: u64,
        virtual_daa_score: u64,
    ) -> MetricsData {
        let now = unix_now();
        MetricsData {
            timestamp_ms: now,
            blocks_submitted: self.blocks_submitted.load(Ordering::Relaxed),
            transactions_submitted: self.transactions_submitted.load(Ordering::Relaxed),
            mempool_size,
            peer_count,
            virtual_daa_score,
            uptime_ms: now.saturating_sub(self.started_at_ms),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perf_counters_increment_and_snapshot() {
        let counters = PerfCounters::new();
        counters.inc_blocks();
        counters.inc_transactions();
        counters.inc_transactions();
        let snap = counters.snapshot(12, 4, 100);
        assert_eq!(snap.blocks_submitted, 1);
        assert_eq!(snap.transactions_submitted, 2);
        assert_eq!(snap.mempool_size, 12);
        assert_eq!(snap.peer_count, 4);
        assert_eq!(snap.virtual_daa_score, 100);
    }
}
