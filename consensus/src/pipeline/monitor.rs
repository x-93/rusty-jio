//! Consensus pipeline telemetry and stage counters.

use std::sync::atomic::{AtomicU64, Ordering};

/// Snapshot of consensus pipeline stage counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PipelineMetrics {
    pub headers_processed: u64,
    pub bodies_processed: u64,
    pub virtual_blocks_processed: u64,
    pub pruning_checks: u64,
    pub orphans_queued: u64,
}

/// Lock-free atomic counters for consensus pipeline stages.
#[derive(Debug, Default)]
pub struct PipelineMonitor {
    headers_processed: AtomicU64,
    bodies_processed: AtomicU64,
    virtual_blocks_processed: AtomicU64,
    pruning_checks: AtomicU64,
    orphans_queued: AtomicU64,
}

impl PipelineMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inc_headers(&self) {
        self.headers_processed.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_bodies(&self) {
        self.bodies_processed.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_virtual(&self) {
        self.virtual_blocks_processed
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_pruning(&self) {
        self.pruning_checks.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_orphans(&self) {
        self.orphans_queued.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> PipelineMetrics {
        PipelineMetrics {
            headers_processed: self.headers_processed.load(Ordering::Relaxed),
            bodies_processed: self.bodies_processed.load(Ordering::Relaxed),
            virtual_blocks_processed: self.virtual_blocks_processed.load(Ordering::Relaxed),
            pruning_checks: self.pruning_checks.load(Ordering::Relaxed),
            orphans_queued: self.orphans_queued.load(Ordering::Relaxed),
        }
    }
}
