use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::common::P2pError;
use crate::core::VersionMessage;
use crate::core::connection_handler::ConnectionHandler;
use crate::core::hub::Hub;
use crate::core::router::MessageHandler;

/// High-level P2P network adaptor managing listener accept loops and peer broadcasts.
pub struct P2pAdaptor {
    hub: Arc<Hub>,
    handler: Arc<ConnectionHandler>,
    stop: Arc<AtomicBool>,
}

impl P2pAdaptor {
    pub fn new(hub: Arc<Hub>, local_version: VersionMessage) -> Self {
        let handler = Arc::new(ConnectionHandler::new(Arc::clone(&hub), local_version));
        Self {
            hub,
            handler,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Spawns a non-blocking TCP accept loop dispatching each peer to `make_router(peer_addr)`.
    pub fn bind_and_listen<F, H>(
        &self,
        listen_addr: SocketAddr,
        make_router: F,
    ) -> Result<SocketAddr, P2pError>
    where
        F: Fn(SocketAddr) -> H + Send + Sync + 'static,
        H: MessageHandler + 'static,
    {
        let listener = TcpListener::bind(listen_addr)?;
        let bound = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let handler = Arc::clone(&self.handler);
        let stop = Arc::clone(&self.stop);
        let factory = Arc::new(make_router);

        thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, peer_addr)) => {
                        let _ = stream.set_nonblocking(false);
                        let h = Arc::clone(&handler);
                        let f = Arc::clone(&factory);
                        thread::spawn(move || {
                            let router = f(peer_addr);
                            let _ = h.serve_inbound(&mut stream, peer_addr, &router);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(bound)
    }
}
