//! Tower middleware atomic counters.

use std::sync::atomic::{AtomicU64, Ordering};

/// Compatibility alias for [`TowerCounters`].
pub type ServiceCounters = TowerCounters;

/// Snapshot of [`TowerCounters`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TowerCountersSnapshot {
    /// Total handled requests.
    pub requests: u64,
    /// Total failed requests.
    pub errors: u64,
    /// Cumulative latency in microseconds.
    pub total_latency_us: u64,
}

/// Atomic counters for Tower request/error/latency tracking.
#[derive(Debug, Default)]
pub struct TowerCounters {
    requests: AtomicU64,
    errors: AtomicU64,
    total_latency_us: AtomicU64,
}

impl TowerCounters {
    /// Records one completed request with `latency_us` microseconds.
    pub fn record_request(&self, latency_us: u64) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        self.total_latency_us
            .fetch_add(latency_us, Ordering::Relaxed);
    }

    /// Records one failed request.
    pub fn record_error(&self) {
        self.errors.fetch_add(1, Ordering::Relaxed);
    }

    /// Captures a point-in-time snapshot of all counters.
    pub fn snapshot(&self) -> TowerCountersSnapshot {
        TowerCountersSnapshot {
            requests: self.requests.load(Ordering::Relaxed),
            errors: self.errors.load(Ordering::Relaxed),
            total_latency_us: self.total_latency_us.load(Ordering::Relaxed),
        }
    }
}
