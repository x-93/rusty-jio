//! Middleware layer definitions.

use crate::counters::ServiceCounters;

/// Lightweight middleware wrapper holding [`ServiceCounters`].
#[derive(Debug, Default)]
pub struct CountingLayer {
    /// Shared service counters.
    pub counters: ServiceCounters,
}
