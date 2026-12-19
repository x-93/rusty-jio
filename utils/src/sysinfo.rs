//! Host system info helpers.

/// Returns available hardware parallelism, falling back to `1`.
pub fn available_parallelism() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
}
