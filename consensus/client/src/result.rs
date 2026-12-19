//! Result alias for `jio-consensus-client`.

use crate::error::Error;

/// Client consensus result type.
pub type Result<T> = std::result::Result<T, Error>;
