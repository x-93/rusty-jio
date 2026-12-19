//! Database connection builder.

use std::path::PathBuf;

/// Configuration for opening a database handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnBuilder {
    /// Filesystem directory for persisted DB files.
    pub db_path: PathBuf,
    /// Open files limit.
    pub files_limit: usize,
}

impl ConnBuilder {
    /// Creates a new builder rooted at `db_path`.
    pub fn with_db_path(db_path: PathBuf) -> Self {
        Self {
            db_path,
            files_limit: 256,
        }
    }
}
