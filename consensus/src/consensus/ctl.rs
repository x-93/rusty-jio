//! Consensus control interface.

/// Lifecycle control commands for consensus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsensusControl {
    /// Pause incoming block processing.
    Pause,
    /// Resume block processing.
    Resume,
}
