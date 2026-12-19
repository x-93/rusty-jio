//! Logger configuration primitives.

use crate::log::consts::DEFAULT_LOG_LEVEL;

/// Minimal logger configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggerConfig {
    /// Filter expression (e.g. `info`).
    pub level: String,
}

impl Default for LoggerConfig {
    fn default() -> Self {
        Self {
            level: String::from(DEFAULT_LOG_LEVEL),
        }
    }
}
