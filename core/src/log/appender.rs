//! Log appender abstractions.

/// Log destination kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppenderKind {
    /// Standard output.
    Stdout,
    /// Rotating log file.
    File,
}
