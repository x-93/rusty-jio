//! Runtime assertion helpers.

/// Ensures `condition` holds, returning an error message otherwise.
pub fn ensure(condition: bool, message: &'static str) -> Result<(), &'static str> {
    if condition { Ok(()) } else { Err(message) }
}
