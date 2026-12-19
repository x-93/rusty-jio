use crate::common::P2pError;
use crate::core::P2pMessage;

/// Trait implemented by P2P flow handlers to process incoming wire messages.
pub trait MessageHandler: Send + Sync {
    fn handle(&self, msg: P2pMessage) -> Result<Vec<P2pMessage>, P2pError>;
}

/// Dispatches incoming [`P2pMessage`] values to a registered [`MessageHandler`].
pub struct Router<H: MessageHandler> {
    handler: H,
}

impl<H: MessageHandler> Router<H> {
    pub fn new(handler: H) -> Self {
        Self { handler }
    }

    pub fn dispatch(&self, msg: P2pMessage) -> Result<Vec<P2pMessage>, P2pError> {
        self.handler.handle(msg)
    }
}
