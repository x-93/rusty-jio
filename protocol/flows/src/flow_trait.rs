use jio_p2p::common::P2pError;
use jio_p2p::core::P2pMessage;

/// Common trait for protocol flow handlers (v5 / v6).
pub trait Flow {
    fn name(&self) -> &'static str;
    fn handle_message(&self, msg: P2pMessage) -> Result<Vec<P2pMessage>, P2pError>;
}
