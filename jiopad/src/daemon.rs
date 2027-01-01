use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const MAX_CONCURRENT_CONNS: usize = 128;
const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(30);
const HEALTH_IO_TIMEOUT: Duration = Duration::from_secs(2);
const HEALTH_MAX_REQUEST_BYTES: usize = 1024;
const ACCEPT_IDLE_SLEEP: Duration = Duration::from_millis(25);

use jio_addresses::{Address, Prefix};
use jio_consensus_core::constants::SOMPI_PER_JIO;
use jio_consensus_notify::notification::Notification;
use jio_core::core::{Core, CoreConfig, CoreError};
use jio_core::service::Service;
use jio_core::signals::ShutdownSignal;
use jio_core::time::unix_now;
use jio_daemon::{JiopadNode, NodeConfig};
use jio_database::KeyValueStore;
use jio_grpc_server::GrpcServer;
use jio_grpc_server::protowire_server::ProtowireGrpcService;
use jio_index_core::UtxoIndexApi;
use jio_notify::scope::Scope;
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::GetBlockRequest;
use jio_wrpc_server::{WrpcEncoding, WrpcServer};

use crate::args::Args;

/// Formats a `kaspad`-style `[INFO]` log line with millisecond UTC-epoch timestamp.
pub fn log_info(msg: &str) {
    let ms = unix_now();
    let secs = ms / 1_000;
    let millis = ms % 1_000;
    println!("{secs}.{millis:03} [INFO] {msg}");
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

struct ActiveSlotGuard(Arc<AtomicUsize>);

impl ActiveSlotGuard {
    fn try_acquire(counter: &Arc<AtomicUsize>, limit: usize) -> Option<Self> {
        let mut current = counter.load(Ordering::Relaxed);
        loop {
            if current >= limit {
                return None;
            }
            match counter.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(Self(Arc::clone(counter))),
                Err(next) => current = next,
            }
        }
    }
}

impl Drop for ActiveSlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn join_handles(handles: &mut Vec<JoinHandle<()>>) {
    for handle in handles.drain(..) {
        let _ = handle.join();
    }
}

fn spawn_accept_loop<F>(
    service_name: &'static str,
    listen_addr: SocketAddr,
    max_conns: usize,
    io_timeout: Duration,
    idle_sleep: Duration,
    shutdown: ShutdownSignal,
    handler: F,
) -> Result<JoinHandle<()>, CoreError>
where
    F: Fn(TcpStream, SocketAddr) + Send + Sync + 'static,
{
    let listener = TcpListener::bind(listen_addr).map_err(|e| CoreError::ServiceFailed {
        service: service_name.to_string(),
        reason: e.to_string(),
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|e| CoreError::ServiceFailed {
            service: service_name.to_string(),
            reason: e.to_string(),
        })?;

    let handler = Arc::new(handler);
    let active = Arc::new(AtomicUsize::new(0));
    thread::Builder::new()
        .name(service_name.to_string())
        .spawn(move || {
            while !shutdown.is_triggered() {
                match listener.accept() {
                    Ok((stream, peer_addr)) => {
                        let Some(slot) = ActiveSlotGuard::try_acquire(&active, max_conns) else {
                            drop(stream);
                            continue;
                        };
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(io_timeout));
                        let _ = stream.set_write_timeout(Some(io_timeout));
                        let h = Arc::clone(&handler);
                        if thread::Builder::new()
                            .spawn(move || {
                                let _slot = slot;
                                h(stream, peer_addr);
                            })
                            .is_err()
                        {
                            // `slot` drops here if spawning fails, releasing the counter immediately.
                            log_info(&format!("{service_name}: failed to spawn worker thread"));
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(idle_sleep);
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|e| CoreError::ServiceFailed {
            service: service_name.to_string(),
            reason: e.to_string(),
        })
}

fn read_http_request_line<R: Read>(reader: &mut R) -> String {
    let mut buf = Vec::with_capacity(128);
    let mut chunk = [0u8; 128];
    while buf.len() < HEALTH_MAX_REQUEST_BYTES {
        let remaining = HEALTH_MAX_REQUEST_BYTES - buf.len();
        let to_read = remaining.min(chunk.len());
        match reader.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(2).any(|w| w == b"\r\n") || buf.contains(&b'\n') {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf)
        .lines()
        .next()
        .unwrap_or("")
        .to_string()
}

fn health_response(first_line: &str) -> (&'static str, &'static str) {
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let path = target.split('?').next().unwrap_or(target);
    if method == "GET" && (path == "/health" || path == "/") {
        ("200 OK", "{\"status\":\"ok\",\"service\":\"jiopad\"}")
    } else {
        ("404 Not Found", "{\"status\":\"not_found\"}")
    }
}

struct HttpHealthService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    grpc_target: SocketAddr,
    wrpc_server: Arc<WrpcServer>,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

fn proxy_bidirectional(mut client: TcpStream, target: SocketAddr) {
    let connect_addr = if target.ip().is_unspecified() {
        SocketAddr::from(([127, 0, 0, 1], target.port()))
    } else {
        target
    };
    let Ok(mut upstream) = TcpStream::connect_timeout(&connect_addr, Duration::from_secs(5)) else {
        return;
    };
    let _ = client.set_read_timeout(None);
    let _ = client.set_write_timeout(None);
    let _ = upstream.set_read_timeout(None);
    let _ = upstream.set_write_timeout(None);

    let (Ok(mut client_r), Ok(mut upstream_w)) = (client.try_clone(), upstream.try_clone()) else {
        return;
    };
    let t1 = thread::spawn(move || {
        let _ = std::io::copy(&mut client_r, &mut upstream_w);
        let _ = upstream_w.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(std::net::Shutdown::Write);
    let _ = t1.join();
}

impl<S: KeyValueStore + 'static> Service for HttpHealthService<S> {
    fn name(&self) -> &'static str {
        "http-health"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let grpc_target = self.grpc_target;
        let wrpc_server = Arc::clone(&self.wrpc_server);
        let node = Arc::clone(&self.node);
        let handle = spawn_accept_loop(
            self.name(),
            self.listen_addr,
            MAX_CONCURRENT_CONNS,
            HEALTH_IO_TIMEOUT,
            Duration::from_millis(25),
            self.shutdown.clone(),
            move |mut stream, _| {
                let mut peek_buf = [0u8; 16];
                let n = stream.peek(&mut peek_buf).unwrap_or(0);
                let prefix = &peek_buf[..n];
                if prefix.starts_with(b"PRI ") {
                    proxy_bidirectional(stream, grpc_target);
                } else if prefix.starts_with(b"GET ")
                    || prefix.starts_with(b"HEAD")
                    || prefix.starts_with(b"POST")
                    || prefix.starts_with(b"PUT ")
                    || prefix.starts_with(b"OPTI")
                {
                    let first_line = read_http_request_line(&mut stream);
                    let (status, body) = health_response(&first_line);
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                } else {
                    let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
                    let _ = wrpc_server.serve_connection(&mut stream, || {
                        node.rpc_counters.record_request(0);
                    });
                }
            },
        )?;
        log_info(&format!(
            "HTTP health / RPC multiplexer listening on {}",
            self.listen_addr
        ));
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct P2pService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    connect_peers: Vec<SocketAddr>,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for P2pService<S> {
    fn name(&self) -> &'static str {
        "p2p-adaptor"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let node = Arc::clone(&self.node);
        let handle = spawn_accept_loop(
            self.name(),
            self.listen_addr,
            MAX_CONCURRENT_CONNS,
            SOCKET_IO_TIMEOUT,
            Duration::from_millis(50),
            self.shutdown.clone(),
            move |mut stream, peer_addr| {
                let _ = node.serve_p2p_peer(&mut stream, peer_addr);
            },
        )?;
        log_info(&format!(
            "P2P listening on {} (protocol v5/v6)",
            self.listen_addr
        ));
        self.handles.push(handle);

        for &peer in &self.connect_peers {
            let dial_node = Arc::clone(&self.node);
            let dial_shutdown = self.shutdown.clone();
            log_info(&format!("Dialing outbound peer {peer}"));
            if let Ok(dial_handle) = thread::Builder::new()
                .name(format!("p2p-dial-{peer}"))
                .spawn(move || {
                    let mut backoff = Duration::from_secs(1);
                    while !dial_shutdown.is_triggered() {
                        match dial_node.connect_p2p_peer(peer) {
                            Ok(()) => backoff = Duration::from_secs(1),
                            Err(err) => {
                                log_info(&format!("Outbound peer {peer} unreachable: {err}"));
                            }
                        }
                        if dial_shutdown.is_triggered() {
                            break;
                        }
                        log_info(&format!(
                            "Reconnecting to outbound peer {peer} in {:?}",
                            backoff
                        ));
                        let mut remaining = backoff;
                        while !remaining.is_zero() && !dial_shutdown.is_triggered() {
                            let step = remaining.min(Duration::from_millis(200));
                            thread::sleep(step);
                            remaining = remaining.saturating_sub(step);
                        }
                        backoff = (backoff * 2).min(Duration::from_secs(10));
                    }
                })
            {
                self.handles.push(dial_handle);
            }
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct WrpcService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    encoding: WrpcEncoding,
    server: Arc<WrpcServer>,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for WrpcService<S> {
    fn name(&self) -> &'static str {
        match self.encoding {
            WrpcEncoding::Json => "wrpc-json-server",
            WrpcEncoding::Borsh => "wrpc-borsh-server",
        }
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let srv = Arc::clone(&self.server);
        let node = Arc::clone(&self.node);
        let handle = spawn_accept_loop(
            self.name(),
            self.listen_addr,
            MAX_CONCURRENT_CONNS,
            SOCKET_IO_TIMEOUT,
            ACCEPT_IDLE_SLEEP,
            self.shutdown.clone(),
            move |mut stream, _| {
                let _ = srv.serve_connection(&mut stream, || {
                    node.rpc_counters.record_request(0);
                });
            },
        )?;
        let label = match self.encoding {
            WrpcEncoding::Json => "JSON",
            WrpcEncoding::Borsh => "Borsh",
        };
        log_info(&format!("wRPC ({label}) listening on {}", self.listen_addr));
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct ProtowireGrpcServerService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    rpc: Arc<dyn RpcApi>,
    node: Arc<JiopadNode<S>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for ProtowireGrpcServerService<S> {
    fn name(&self) -> &'static str {
        "grpc-server"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let listen_addr = self.listen_addr;
        let rpc = Arc::clone(&self.rpc);
        let notifier = Arc::clone(&self.node.notifier);
        let counters = Arc::clone(&self.node.rpc_counters);
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
        self.shutdown_tx = Some(shutdown_tx);

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;

        let handle = thread::Builder::new()
            .name(self.name().to_string())
            .spawn(move || {
                let svc = ProtowireGrpcService::new(rpc, Some(notifier))
                    .with_on_request(Arc::new(move || {
                        counters.record_request(0);
                    }));
                if let Err(err) = rt.block_on(svc.serve_until(listen_addr, shutdown_rx)) {
                    log_info(&format!("gRPC server error on {listen_addr}: {err}"));
                }
            })
            .map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;

        log_info(&format!(
            "gRPC (protowire.RPC/MessageStream) listening on {listen_addr}"
        ));
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct GrpcBorshService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    server: Arc<GrpcServer>,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for GrpcBorshService<S> {
    fn name(&self) -> &'static str {
        "grpc-borsh-server"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let srv = Arc::clone(&self.server);
        let node = Arc::clone(&self.node);
        let handle = spawn_accept_loop(
            self.name(),
            self.listen_addr,
            MAX_CONCURRENT_CONNS,
            SOCKET_IO_TIMEOUT,
            ACCEPT_IDLE_SLEEP,
            self.shutdown.clone(),
            move |mut stream, _| {
                let _ = srv.serve_one(&mut stream);
                node.rpc_counters.record_request(0);
            },
        )?;
        log_info(&format!("gRPC (Borsh) listening on {}", self.listen_addr));
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct PerfMonitorService<S: KeyValueStore + 'static> {
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for PerfMonitorService<S> {
    fn name(&self) -> &'static str {
        "perf-monitor"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let handle = thread::Builder::new()
            .name(self.name().to_string())
            .spawn(move || {
                let mut last_daa = 0u64;
                while !shutdown.is_triggered() {
                    // Poll shutdown frequently so `stop()` returns promptly.
                    for _ in 0..100 {
                        if shutdown.is_triggered() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                    if let Ok(dag) = node.rpc.get_block_dag_info() {
                        let mempool_len = node.mempool.read().map(|m| m.len() as u64).unwrap_or(0);
                        let peers = node.connection_manager.peer_count() as u64;
                        let snap = node
                            .perf
                            .snapshot(mempool_len, peers, dag.virtual_daa_score);
                        let delta = dag.virtual_daa_score.saturating_sub(last_daa);
                        last_daa = dag.virtual_daa_score;
                        let bps = delta as f64 / 10.0;
                        let supply_jio = node
                            .utxo_index
                            .as_ref()
                            .map(|idx| idx.get_circulating_supply() as f64 / SOMPI_PER_JIO as f64)
                            .unwrap_or(0.0);
                        log_info(&format!(
                            "Processed {} blocks in the last 10s ({:.2} bps, daa_score={}, tips={}, bits={:#010x}, supply={:.2} JIO, mempool={}, peers={}, rpc_reqs={})",
                            delta,
                            bps,
                            snap.virtual_daa_score,
                            dag.tip_hashes.len(),
                            dag.difficulty_bits,
                            supply_jio,
                            snap.mempool_size,
                            snap.peer_count,
                            node.rpc_counters.snapshot().requests
                        ));
                    }
                }
            })
            .map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct BlockEventLoggerService<S: KeyValueStore + 'static> {
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for BlockEventLoggerService<S> {
    fn name(&self) -> &'static str {
        "block-event-logger"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let (sub_id, rx) = node.notifier.subscribe(Scope::BlockAdded, 256);
        let handle = thread::Builder::new()
            .name(self.name().to_string())
            .spawn(move || {
                while !shutdown.is_triggered() {
                    match rx.try_recv() {
                        Ok(Notification::BlockAdded { hash }) => {
                            let (daa, txs, reward_jio) = match node.rpc.get_block(GetBlockRequest {
                                hash,
                                include_transactions: true,
                            }) {
                                Ok(resp) => match resp.block {
                                    Some(b) => {
                                        let reward: u64 = b
                                            .transactions
                                            .first()
                                            .map(|tx| tx.outputs.iter().map(|o| o.value).sum())
                                            .unwrap_or(0);
                                        (
                                            b.header.daa_score,
                                            b.transactions.len(),
                                            reward as f64 / SOMPI_PER_JIO as f64,
                                        )
                                    }
                                    None => (0, 0, 0.0),
                                },
                                Err(_) => (0, 0, 0.0),
                            };
                            let supply_jio = node
                                .utxo_index
                                .as_ref()
                                .map(|idx| {
                                    idx.get_circulating_supply() as f64 / SOMPI_PER_JIO as f64
                                })
                                .unwrap_or(0.0);
                            log_info(&format!(
                                "Accepted block {hash} (daa_score={daa}, txs={txs}, coinbase={reward_jio:.2} JIO, supply={supply_jio:.2} JIO)"
                            ));
                            node.broadcast_block_inv(hash);
                        }
                        Ok(_) => {}
                        Err(jio_utils::channel::ChannelError::Empty) => {
                            thread::sleep(Duration::from_millis(50));
                        }
                        Err(_) => break,
                    }
                }
                node.notifier.unsubscribe(sub_id);
            })
            .map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

struct CpuMinerService<S: KeyValueStore + 'static> {
    node: Arc<JiopadNode<S>>,
    prefix: Prefix,
    mining_address: Option<String>,
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl<S: KeyValueStore + 'static> Service for CpuMinerService<S> {
    fn name(&self) -> &'static str {
        "cpu-miner"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let miner_node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let miner_addr = self.mining_address.clone().unwrap_or_else(|| {
            Address::from_pq_pubkey(self.prefix, 0x02, b"jiopad-miner").encode()
        });
        log_info(&format!("CPU miner enabled (pay_address={miner_addr})"));
        let handle = thread::Builder::new()
            .name(self.name().to_string())
            .spawn(move || {
                while !shutdown.is_triggered() {
                    match miner_node.mine_one_block(&miner_addr, 250_000) {
                        Ok(Some(hash)) => {
                            let daa = miner_node
                                .rpc
                                .get_block_dag_info()
                                .map(|d| d.virtual_daa_score)
                                .unwrap_or(0);
                            log_info(&format!(
                                "Accepted block {hash} via CPU miner (daa_score={daa})"
                            ));
                        }
                        Ok(None) => {}
                        Err(err) => log_info(&format!("CPU miner error: {err}")),
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            })
            .map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        self.handles.push(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        join_handles(&mut self.handles);
        Ok(())
    }
}

/// Binds gRPC and wRPC services backed by [`JiopadNode::rpc`] into `core`.
pub fn bind_rpc<S: KeyValueStore + 'static>(
    core: &mut Core,
    args: &Args,
    node: &Arc<JiopadNode<S>>,
) {
    let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;
    let shutdown = core.shutdown_signal();
    core.bind_service(Box::new(ProtowireGrpcServerService {
        listen_addr: args.grpc_listen,
        rpc: Arc::clone(&rpc),
        node: Arc::clone(node),
        shutdown_tx: None,
        handles: Vec::new(),
    }));
    if let Some(grpc_borsh_addr) = args.grpc_borsh_listen {
        core.bind_service(Box::new(GrpcBorshService {
            listen_addr: grpc_borsh_addr,
            server: Arc::new(GrpcServer::new(Arc::clone(&rpc))),
            node: Arc::clone(node),
            shutdown: shutdown.clone(),
            handles: Vec::new(),
        }));
    }
    core.bind_service(Box::new(WrpcService {
        listen_addr: args.rpc_listen,
        encoding: WrpcEncoding::Json,
        server: Arc::new(WrpcServer::new(Arc::clone(&rpc), WrpcEncoding::Json)),
        node: Arc::clone(node),
        shutdown: shutdown.clone(),
        handles: Vec::new(),
    }));
    if let Some(borsh_addr) = args.rpc_borsh_listen {
        core.bind_service(Box::new(WrpcService {
            listen_addr: borsh_addr,
            encoding: WrpcEncoding::Borsh,
            server: Arc::new(WrpcServer::new(rpc, WrpcEncoding::Borsh)),
            node: Arc::clone(node),
            shutdown,
            handles: Vec::new(),
        }));
    }
}

fn build_core_for_node<S: KeyValueStore + 'static>(
    args: &Args,
    node: Arc<JiopadNode<S>>,
    storage_mode: &str,
) -> Result<Core, String> {
    let core_config = CoreConfig {
        network_name: node.consensus_manager.params().network_name(),
        data_dir: args.appdir.clone(),
    };
    let mut core = Core::try_new(core_config).map_err(|e| e.to_string())?;
    let shutdown = core.shutdown_signal();

    log_info(&format!(
        "jiopad {} initializing on {} (genesis={}, storage={}, utxoindex={}, allocator={})",
        env!("CARGO_PKG_VERSION"),
        node.consensus_manager.params().network_name(),
        node.consensus_manager.params().genesis.hash,
        storage_mode,
        args.utxoindex,
        jio_utils_alloc::allocator_name(),
    ));

    core.bind_service(Box::new(P2pService {
        listen_addr: args.p2p_listen,
        connect_peers: args.connect_peers.clone(),
        node: Arc::clone(&node),
        shutdown: shutdown.clone(),
        handles: Vec::new(),
    }));
    bind_rpc(&mut core, args, &node);
    if let Some(listen_addr) = args.health_listen {
        let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;
        core.bind_service(Box::new(HttpHealthService {
            listen_addr,
            grpc_target: args.grpc_listen,
            wrpc_server: Arc::new(WrpcServer::new(rpc, WrpcEncoding::Json)),
            node: Arc::clone(&node),
            shutdown: shutdown.clone(),
            handles: Vec::new(),
        }));
    }
    core.bind_service(Box::new(BlockEventLoggerService {
        node: Arc::clone(&node),
        shutdown: shutdown.clone(),
        handles: Vec::new(),
    }));
    core.bind_service(Box::new(PerfMonitorService {
        node: Arc::clone(&node),
        shutdown: shutdown.clone(),
        handles: Vec::new(),
    }));
    if args.mine {
        let prefix = match args.network.network_type {
            jio_consensus_core::network::NetworkType::Mainnet => Prefix::Mainnet,
            _ => Prefix::Testnet,
        };
        core.bind_service(Box::new(CpuMinerService {
            node,
            prefix,
            mining_address: args.mining_address.clone(),
            shutdown,
            handles: Vec::new(),
        }));
    }

    Ok(core)
}

/// Mirrors `kaspad`'s `daemon::create_core`: instantiates consensus (disk-backed by default
/// or in-memory with `--in-memory`), index processor, P2P adaptor, RPC services, and telemetry.
pub fn create_core(args: &Args) -> Result<Core, String> {
    let node_config = NodeConfig {
        network: args.network,
        enable_utxo_index: args.utxoindex,
        ..NodeConfig::default()
    };
    if args.in_memory {
        let node = Arc::new(JiopadNode::new_in_memory(node_config).map_err(|e| e.to_string())?);
        build_core_for_node(args, node, "in-memory")
    } else {
        let db_dir = args.appdir.join(args.network.to_string());
        let node =
            Arc::new(JiopadNode::open_disk(node_config, &db_dir).map_err(|e| e.to_string())?);
        build_core_for_node(args, node, &db_dir.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn create_core_starts_and_stops_all_services_cleanly() {
        let args = Args {
            network: jio_consensus_core::network::NetworkId::new(
                jio_consensus_core::network::NetworkType::Devnet,
            ),
            in_memory: true,
            rpc_listen: "127.0.0.1:0".parse().unwrap(),
            p2p_listen: "127.0.0.1:0".parse().unwrap(),
            grpc_listen: "127.0.0.1:0".parse().unwrap(),
            mine: false,
            ..Args::default()
        };
        let mut core = create_core(&args).unwrap();
        core.start().unwrap();
        core.stop().unwrap();
    }

    #[test]
    fn health_request_line_parsing_handles_queries_and_fragments() {
        struct Fragmented<'a> {
            chunks: &'a [&'a [u8]],
            idx: usize,
        }
        impl Read for Fragmented<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some(chunk) = self.chunks.get(self.idx) else {
                    return Ok(0);
                };
                self.idx += 1;
                let n = chunk.len().min(buf.len());
                buf[..n].copy_from_slice(&chunk[..n]);
                Ok(n)
            }
        }

        let mut req = Fragmented {
            chunks: &[
                b"GET /hea",
                b"lth?verbose=1 HTTP/1.1\r\n",
                b"Host: x\r\n\r\n",
            ],
            idx: 0,
        };
        let line = read_http_request_line(&mut req);
        assert_eq!(health_response(&line).0, "200 OK");
        assert_eq!(
            health_response(&read_http_request_line(&mut Cursor::new(
                b"GET /health\r\n"
            )))
            .0,
            "200 OK"
        );
        assert_eq!(health_response("GET /nope HTTP/1.1").0, "404 Not Found");
        assert_eq!(health_response("POST /health HTTP/1.1").0, "404 Not Found");
    }
}
