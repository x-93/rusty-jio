//! File descriptor budget calculation helpers.

/// Computes a safe file descriptor allocation for database and network subsystems.
pub fn compute_fd_budget(limit: usize, reserved: usize) -> usize {
    limit.saturating_sub(reserved)
}
