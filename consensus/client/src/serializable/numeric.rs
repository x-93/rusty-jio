//! Numeric serialization wrappers.

/// Parses a decimal `u64` string.
pub fn parse_u64(input: &str) -> Result<u64, std::num::ParseIntError> {
    input.parse()
}
