use std::net::SocketAddr;

/// Abstraction for UPnP / NAT-PMP port mapping extenders.
pub trait PortMappingExtender: Send + Sync {
    fn ensure_mapping(&self, local_addr: SocketAddr) -> Result<SocketAddr, String>;
}

/// Default no-op port mapper when UPnP is disabled.
#[derive(Debug, Default)]
pub struct NoopPortMapper;

impl PortMappingExtender for NoopPortMapper {
    fn ensure_mapping(&self, local_addr: SocketAddr) -> Result<SocketAddr, String> {
        Ok(local_addr)
    }
}
