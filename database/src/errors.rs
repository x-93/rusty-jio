//! Errors returned by database operations.

use std::fmt;

/// Database storage errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    /// Internal synchronization lock was poisoned.
    LockPoisoned,
    /// Requested key was not found.
    KeyNotFound,
    /// Backend-specific error message.
    Backend(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LockPoisoned => f.write_str("database lock poisoned"),
            Self::KeyNotFound => f.write_str("key not found"),
            Self::Backend(msg) => write!(f, "database backend error: {msg}"),
        }
    }
}

impl std::error::Error for DbError {}
