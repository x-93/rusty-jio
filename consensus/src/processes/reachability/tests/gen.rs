//! Test DAG generator helpers for reachability tests.

use crate::processes::reachability::interval::Interval;

/// Returns a root reachability interval covering `[1, u64::MAX]`.
pub const fn root_interval() -> Interval {
    Interval {
        start: 1,
        end: u64::MAX,
    }
}
