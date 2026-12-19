//! Client consensus errors.

use std::fmt;

/// Errors returned by client-side consensus models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Invalid input or outpoint payload.
    InvalidInput(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => write!(f, "invalid consensus client input: {msg}"),
        }
    }
}

impl std::error::Error for Error {}
