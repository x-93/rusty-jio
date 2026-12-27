use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::RwLock;

use crate::common::ProtocolVersion;

/// Cumulative misbehavior score at or above which a peer is disconnected and banned.
pub const BAN_SCORE_THRESHOLD: u32 = 100;
/// Maximum number of distinct peer addresses tracked by [`PeerScorer`] to bound RAM.
pub const MAX_SCORED_PEERS: usize = 4_096;
/// No penalty (e.g., `DuplicateBlock`, `MissingParent`).
pub const PENALTY_NONE: u32 = 0;
/// Penalty for invalid proof-of-work (instant ban).
pub const PENALTY_INVALID_POW: u32 = 100;
/// Penalty for invalid header/block consensus rules (instant ban).
pub const PENALTY_INVALID_HEADER: u32 = 100;
/// Penalty for invalid transaction or UTXO rule violation.
pub const PENALTY_INVALID_TX: u32 = 50;
/// Penalty for invalid QuHash commitment / pruning-point snapshot.
pub const PENALTY_INVALID_QUHASH: u32 = 50;
/// Penalty for oversized or malformed wire frames (instant ban).
pub const PENALTY_MALFORMED_FRAME: u32 = 100;
/// Penalty for violating per-message vector or string bounds (instant ban).
pub const PENALTY_MESSAGE_BOUNDS: u32 = 100;

/// Result of recording a misbehavior penalty for a peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PenaltyOutcome {
    pub total_score: u32,
    pub should_ban: bool,
}

/// Bounded, thread-safe per-peer misbehavior scorer with saturating addition.
#[derive(Debug)]
pub struct PeerScorer {
    threshold: u32,
    max_peers: usize,
    state: RwLock<ScorerState>,
}

#[derive(Debug, Default)]
struct ScorerState {
    scores: HashMap<SocketAddr, u32>,
    order: VecDeque<SocketAddr>,
}

impl Default for PeerScorer {
    fn default() -> Self {
        Self::new(BAN_SCORE_THRESHOLD)
    }
}

impl PeerScorer {
    pub fn new(threshold: u32) -> Self {
        Self::with_capacity(threshold, MAX_SCORED_PEERS)
    }

    pub fn with_capacity(threshold: u32, max_peers: usize) -> Self {
        Self {
            threshold: threshold.max(1),
            max_peers: max_peers.max(1),
            state: RwLock::new(ScorerState::default()),
        }
    }

    pub fn threshold(&self) -> u32 {
        self.threshold
    }

    pub fn tracked_peers(&self) -> usize {
        self.state.read().map(|s| s.scores.len()).unwrap_or(0)
    }

    /// Adds `points` to `addr`'s cumulative score and returns whether the ban threshold was reached.
    pub fn record_penalty(&self, addr: SocketAddr, points: u32) -> PenaltyOutcome {
        if points == 0 {
            let current = self.score(addr);
            return PenaltyOutcome {
                total_score: current,
                should_ban: current >= self.threshold,
            };
        }
        let Ok(mut state) = self.state.write() else {
            return PenaltyOutcome {
                total_score: points,
                should_ban: points >= self.threshold,
            };
        };
        if let Some(existing) = state.scores.get_mut(&addr) {
            *existing = existing.saturating_add(points);
            let total_score = *existing;
            return PenaltyOutcome {
                total_score,
                should_ban: total_score >= self.threshold,
            };
        }
        while state.scores.len() >= self.max_peers {
            if let Some(evicted) = state.order.pop_front() {
                state.scores.remove(&evicted);
            } else {
                break;
            }
        }
        state.scores.insert(addr, points);
        state.order.push_back(addr);
        PenaltyOutcome {
            total_score: points,
            should_ban: points >= self.threshold,
        }
    }

    pub fn score(&self, addr: SocketAddr) -> u32 {
        self.state
            .read()
            .ok()
            .and_then(|s| s.scores.get(&addr).copied())
            .unwrap_or(0)
    }

    pub fn clear(&self, addr: SocketAddr) {
        if let Ok(mut state) = self.state.write() {
            if state.scores.remove(&addr).is_some() {
                state.order.retain(|a| *a != addr);
            }
        }
    }
}

/// Connected peer descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub addr: SocketAddr,
    pub protocol_version: ProtocolVersion,
    pub user_agent: String,
    pub is_outbound: bool,
    pub services: u64,
}

impl Peer {
    pub fn new(
        addr: SocketAddr,
        protocol_version: ProtocolVersion,
        user_agent: impl Into<String>,
        is_outbound: bool,
        services: u64,
    ) -> Self {
        Self {
            addr,
            protocol_version,
            user_agent: user_agent.into(),
            is_outbound,
            services,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_scorer_stays_bounded_at_max_scored_peers() {
        let scorer = PeerScorer::new(BAN_SCORE_THRESHOLD);
        let overflow = 64usize;
        for i in 0..(MAX_SCORED_PEERS + overflow) {
            let octets = (i as u32).to_be_bytes();
            let addr = SocketAddr::from((octets, 16111));
            scorer.record_penalty(addr, 10);
        }
        assert_eq!(scorer.tracked_peers(), MAX_SCORED_PEERS);

        // Oldest entries should have been evicted.
        let oldest = SocketAddr::from(([0, 0, 0, 0], 16111));
        assert_eq!(scorer.score(oldest), 0);

        // Newest entry should still be present and clearable.
        let last_idx = (MAX_SCORED_PEERS + overflow - 1) as u32;
        let newest = SocketAddr::from((last_idx.to_be_bytes(), 16111));
        assert_eq!(scorer.score(newest), 10);
        scorer.clear(newest);
        assert_eq!(scorer.score(newest), 0);
        assert_eq!(scorer.tracked_peers(), MAX_SCORED_PEERS - 1);
    }
}
