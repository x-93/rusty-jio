//! Networking address and port parsing helpers.

use std::net::SocketAddr;

/// Parses a socket address string.
pub fn parse_socket_addr(input: &str) -> Result<SocketAddr, std::net::AddrParseError> {
    input.parse()
}
