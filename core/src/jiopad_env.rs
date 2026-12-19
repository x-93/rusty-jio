//! Environment inspection helpers for node startup.

/// Returns the configured environment variable or `None`.
pub fn env_var(key: &str) -> Option<String> {
    std::env::var(key).ok()
}
