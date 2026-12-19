//! String serialization wrappers.

/// Trims whitespace from serialized string inputs.
pub fn normalize_str(input: &str) -> &str {
    input.trim()
}
