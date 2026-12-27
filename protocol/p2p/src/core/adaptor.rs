use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::common::{DEFAULT_HANDSHAKE_TIMEOUT_SECS, DEFAULT_MAX_INBOUND_PEERS, P2pError};
use crate::core::VersionMessage;
use crate::core::connection_handler::ConnectionHandler;
use crate::core::hub::Hub;
use crate::core::router::MessageHandler;

/// Optional admission predicate (e.g., backed by `AddressManager::is_banned` / `ConnectionManager`).
pub type AdmissionCheck = Arc<dyn Fn(SocketAddr) -> bool + Send + Sync>;

struct ActivePeerGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for ActivePeerGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// High-level P2P network adaptor managing listener accept loops and peer broadcasts.
pub struct P2pAdaptor {
    hub: Arc<Hub>,
    handler: Arc<ConnectionHandler>,
    stop: Arc<AtomicBool>,
    max_inbound: usize,
    active_inbound: Arc<AtomicUsize>,
    admission_check: Option<AdmissionCheck>,
}

impl P2pAdaptor {
    pub fn new(hub: Arc<Hub>, local_version: VersionMessage) -> Self {
        let handler = Arc::new(ConnectionHandler::new(Arc::clone(&hub), local_version));
        Self {
            hub,
            handler,
            stop: Arc::new(AtomicBool::new(false)),
            max_inbound: DEFAULT_MAX_INBOUND_PEERS,
            active_inbound: Arc::new(AtomicUsize::new(0)),
            admission_check: None,
        }
    }

    pub fn with_max_inbound(mut self, max_inbound: usize) -> Self {
        self.max_inbound = max_inbound.max(1);
        self
    }

    pub fn with_admission_check(mut self, check: AdmissionCheck) -> Self {
        self.admission_check = Some(check);
        self
    }

    pub fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }

    pub fn active_inbound(&self) -> usize {
        self.active_inbound.load(Ordering::Acquire)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Spawns a non-blocking TCP accept loop enforcing `max_inbound`, optional admission/ban
    /// checks, and handshake/IO timeouts before dispatching each peer to `make_router(peer_addr)`.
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
        let max_inbound = self.max_inbound;
        let active_inbound = Arc::clone(&self.active_inbound);
        let admission_check = self.admission_check.clone();

        thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, peer_addr)) => {
                        if let Some(ref check) = admission_check {
                            if !check(peer_addr) {
                                drop(stream);
                                continue;
                            }
                        }
                        if active_inbound.load(Ordering::Acquire) >= max_inbound {
                            drop(stream);
                            continue;
                        }
                        active_inbound.fetch_add(1, Ordering::AcqRel);
                        let guard = ActivePeerGuard {
                            counter: Arc::clone(&active_inbound),
                        };
                        let _ = stream.set_nonblocking(false);
                        let hs_timeout = Duration::from_secs(DEFAULT_HANDSHAKE_TIMEOUT_SECS);
                        let _ = stream.set_read_timeout(Some(hs_timeout));
                        let _ = stream.set_write_timeout(Some(hs_timeout));
                        let h = Arc::clone(&handler);
                        let f = Arc::clone(&factory);
                        thread::spawn(move || {
                            let _guard = guard;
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
