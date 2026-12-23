//! Networking address and port parsing helpers.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

/// Parses a socket address string.
pub fn parse_socket_addr(input: &str) -> Result<SocketAddr, std::net::AddrParseError> {
    input.parse()
}

/// Network IP address with optional port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NetAddress {
    pub ip: IpAddr,
    pub port: u16,
}

impl NetAddress {
    pub const fn new(ip: IpAddr, port: u16) -> Self {
        Self { ip, port }
    }
}

impl From<SocketAddr> for NetAddress {
    fn from(addr: SocketAddr) -> Self {
        Self {
            ip: addr.ip(),
            port: addr.port(),
        }
    }
}

impl From<NetAddress> for SocketAddr {
    fn from(addr: NetAddress) -> Self {
        SocketAddr::new(addr.ip, addr.port)
    }
}

impl fmt::Display for NetAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.ip, self.port)
    }
}

/// Contextual network listen address (`ip` with optional `port`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContextualNetAddress {
    pub ip: IpAddr,
    pub port: Option<u16>,
}

impl ContextualNetAddress {
    pub const fn new(ip: IpAddr, port: Option<u16>) -> Self {
        Self { ip, port }
    }

    pub const fn unspecified() -> Self {
        Self {
            ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: None,
        }
    }

    pub fn with_default_port(self, default_port: u16) -> NetAddress {
        NetAddress::new(self.ip, self.port.unwrap_or(default_port))
    }
}

impl Default for ContextualNetAddress {
    fn default() -> Self {
        Self::unspecified()
    }
}

impl FromStr for ContextualNetAddress {
    type Err = std::net::AddrParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(sock) = s.parse::<SocketAddr>() {
            return Ok(Self::new(sock.ip(), Some(sock.port())));
        }
        let ip = s.parse::<IpAddr>()?;
        Ok(Self::new(ip, None))
    }
}

impl fmt::Display for ContextualNetAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.port {
            Some(p) => write!(f, "{}:{}", self.ip, p),
            None => write!(f, "{}", self.ip),
        }
    }
}
