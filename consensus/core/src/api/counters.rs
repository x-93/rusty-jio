//! Consensus runtime atomic counters and snapshot reporting.

use std::sync::atomic::{AtomicU64, Ordering};

/// Point-in-time snapshot of [`ConsensusCounters`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConsensusCountersSnapshot {
    /// Total headers validated.
    pub header_counts: u64,
    /// Total blocks accepted.
    pub block_counts: u64,
    /// Total transactions processed.
    pub tx_counts: u64,
    /// Total selected-chain blocks processed.
    pub chain_block_counts: u64,
    /// Cumulative block mass processed.
    pub mass_counts: u64,
}

/// Thread-safe atomic counters tracking consensus throughput.
#[derive(Debug, Default)]
pub struct ConsensusCounters {
    header_counts: AtomicU64,
    block_counts: AtomicU64,
    tx_counts: AtomicU64,
    chain_block_counts: AtomicU64,
    mass_counts: AtomicU64,
}

impl ConsensusCounters {
    /// Increments processed header count by 1.
    pub fn record_header(&self) {
        self.header_counts.fetch_add(1, Ordering::Relaxed);
    }

    /// Increments accepted block count by 1.
    pub fn record_block(&self) {
        self.block_counts.fetch_add(1, Ordering::Relaxed);
    }

    /// Adds `count` processed transactions.
    pub fn record_txs(&self, count: u64) {
        self.tx_counts.fetch_add(count, Ordering::Relaxed);
    }

    /// Increments selected-chain block count by 1.
    pub fn record_chain_block(&self) {
        self.chain_block_counts.fetch_add(1, Ordering::Relaxed);
    }

    /// Adds `mass` units to cumulative processed mass.
    pub fn record_mass(&self, mass: u64) {
        self.mass_counts.fetch_add(mass, Ordering::Relaxed);
    }

    /// Returns total processed blocks.
    pub fn blocks_processed(&self) -> u64 {
        self.block_counts.load(Ordering::Relaxed)
    }

    /// Captures a snapshot of all counters.
    pub fn snapshot(&self) -> ConsensusCountersSnapshot {
        ConsensusCountersSnapshot {
            header_counts: self.header_counts.load(Ordering::Relaxed),
            block_counts: self.block_counts.load(Ordering::Relaxed),
            tx_counts: self.tx_counts.load(Ordering::Relaxed),
            chain_block_counts: self.chain_block_counts.load(Ordering::Relaxed),
            mass_counts: self.mass_counts.load(Ordering::Relaxed),
        }
    }
}
