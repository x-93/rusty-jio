//! WASM consensus utility helpers.

use jio_consensus_core::header::Header;

/// Returns the header's protocol version.
pub const fn header_version(header: &Header) -> u16 {
    header.version
}
