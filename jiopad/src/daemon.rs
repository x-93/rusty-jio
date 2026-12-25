use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

const MAX_CONCURRENT_CONNS: usize = 128;
const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(30);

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

struct HttpHealthService {
    listen_addr: SocketAddr,
    shutdown: ShutdownSignal,
}

impl Service for HttpHealthService {
    fn name(&self) -> &'static str {
        "http-health"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let listener =
            TcpListener::bind(self.listen_addr).map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        listener
            .set_nonblocking(true)
            .map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        log_info(&format!("HTTP health listening on {}", self.listen_addr));

        let shutdown = self.shutdown.clone();
        thread::spawn(move || {
            while !shutdown.is_triggered() {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut request = [0u8; 1024];
                        let count = stream.read(&mut request).unwrap_or(0);
                        let first_line = std::str::from_utf8(&request[..count])
                            .ok()
                            .and_then(|request| request.lines().next())
                            .unwrap_or("");
                        let (status, body) = if first_line.starts_with("GET /health ")
                            || first_line.starts_with("GET / ")
                        {
                            ("200 OK", "{\"status\":\"ok\",\"service\":\"jiopad\"}")
                        } else {
                            ("404 Not Found", "{\"status\":\"not_found\"}")
                        };
                        let response = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        Ok(())
    }
}

struct P2pService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    connect_peers: Vec<SocketAddr>,
    enable_dns_seeding: bool,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
}

fn spawn_peer_connector<S: KeyValueStore + 'static>(
    node: Arc<JiopadNode<S>>,
    peer: SocketAddr,
    shutdown: ShutdownSignal,
) {
    log_info(&format!("Dialing outbound peer {peer}"));
    thread::spawn(move || {
        while !shutdown.is_triggered() {
            if let Err(err) = node.connect_p2p_peer(peer) {
                log_info(&format!("Peer {peer} disconnected: {err}"));
            }
            for _ in 0..50 {
                if shutdown.is_triggered() {
                    break;
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
    });
}

impl<S: KeyValueStore + 'static> Service for P2pService<S> {
    fn name(&self) -> &'static str {
        "p2p-adaptor"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let listener =
            TcpListener::bind(self.listen_addr).map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        let _ = listener.set_nonblocking(true);
        log_info(&format!(
            "P2P listening on {} (protocol v5/v6)",
            self.listen_addr
        ));

        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let active = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            while !shutdown.is_triggered() {
                match listener.accept() {
                    Ok((mut stream, peer_addr)) => {
                        if active.load(Ordering::Relaxed) >= MAX_CONCURRENT_CONNS {
                            drop(stream);
                            continue;
                        }
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
                        let peer_node = Arc::clone(&node);
                        let active_c = Arc::clone(&active);
                        active_c.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || {
                            let _ = peer_node.serve_p2p_peer(&mut stream, peer_addr);
                            active_c.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => break,
                }
            }
        });

        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let configured_peers = self.connect_peers.clone();
        let seeders = if configured_peers.is_empty() && self.enable_dns_seeding {
            node.consensus_manager.params().dns_seeders.to_vec()
        } else {
            Vec::new()
        };
        let seed_port = node.consensus_manager.params().default_p2p_port();
        thread::spawn(move || {
            if !configured_peers.is_empty() {
                for peer in configured_peers {
                    if shutdown.is_triggered() {
                        break;
                    }
                    spawn_peer_connector(Arc::clone(&node), peer, shutdown.clone());
                }
                return;
            }
            if seeders.is_empty() {
                log_info(
                    "DNS seeding is disabled or no seeders are configured; waiting for inbound peers",
                );
                return;
            }

            let mut discovered = Vec::new();
            while !shutdown.is_triggered() {
                for seeder in &seeders {
                    if shutdown.is_triggered() {
                        break;
                    }
                    let endpoint = format!("{seeder}:{seed_port}");
                    match endpoint.to_socket_addrs() {
                        Ok(addresses) => {
                            for peer in addresses {
                                if discovered.contains(&peer) {
                                    continue;
                                }
                                discovered.push(peer);
                                spawn_peer_connector(Arc::clone(&node), peer, shutdown.clone());
                            }
                        }
                        Err(err) => {
                            log_info(&format!("Could not resolve DNS seeder {seeder}: {err}"))
                        }
                    }
                }
                if discovered.is_empty() {
                    log_info("No bootstrap peers resolved; retrying DNS seeders in 60 seconds");
                }
                for _ in 0..300 {
                    if shutdown.is_triggered() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
            }
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        Ok(())
    }
}

struct WrpcService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    server: Arc<WrpcServer>,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
}

impl<S: KeyValueStore + 'static> Service for WrpcService<S> {
    fn name(&self) -> &'static str {
        "wrpc-server"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let listener =
            TcpListener::bind(self.listen_addr).map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        let _ = listener.set_nonblocking(true);
        log_info(&format!("wRPC (JSON) listening on {}", self.listen_addr));

        let srv = Arc::clone(&self.server);
        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let active = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            while !shutdown.is_triggered() {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if active.load(Ordering::Relaxed) >= MAX_CONCURRENT_CONNS {
                            drop(stream);
                            continue;
                        }
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
                        let s = Arc::clone(&srv);
                        let n = Arc::clone(&node);
                        let active_c = Arc::clone(&active);
                        active_c.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || {
                            let _ = s.serve_one(&mut stream);
                            n.rpc_counters.record_request(0);
                            active_c.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        Ok(())
    }
}

struct GrpcService<S: KeyValueStore + 'static> {
    listen_addr: SocketAddr,
    server: Arc<GrpcServer>,
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
}

impl<S: KeyValueStore + 'static> Service for GrpcService<S> {
    fn name(&self) -> &'static str {
        "grpc-server"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let listener =
            TcpListener::bind(self.listen_addr).map_err(|e| CoreError::ServiceFailed {
                service: self.name().to_string(),
                reason: e.to_string(),
            })?;
        let _ = listener.set_nonblocking(true);
        log_info(&format!("gRPC listening on {}", self.listen_addr));

        let srv = Arc::clone(&self.server);
        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let active = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            while !shutdown.is_triggered() {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if active.load(Ordering::Relaxed) >= MAX_CONCURRENT_CONNS {
                            drop(stream);
                            continue;
                        }
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
                        let s = Arc::clone(&srv);
                        let n = Arc::clone(&node);
                        let active_c = Arc::clone(&active);
                        active_c.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || {
                            let _ = s.serve_one(&mut stream);
                            n.rpc_counters.record_request(0);
                            active_c.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        Ok(())
    }
}

struct PerfMonitorService<S: KeyValueStore + 'static> {
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
}

impl<S: KeyValueStore + 'static> Service for PerfMonitorService<S> {
    fn name(&self) -> &'static str {
        "perf-monitor"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        thread::spawn(move || {
            let mut last_daa = 0u64;
            while !shutdown.is_triggered() {
                thread::sleep(Duration::from_secs(10));
                if shutdown.is_triggered() {
                    break;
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
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        Ok(())
    }
}

struct BlockEventLoggerService<S: KeyValueStore + 'static> {
    node: Arc<JiopadNode<S>>,
    shutdown: ShutdownSignal,
}

impl<S: KeyValueStore + 'static> Service for BlockEventLoggerService<S> {
    fn name(&self) -> &'static str {
        "block-event-logger"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let (sub_id, rx) = node.notifier.subscribe(Scope::BlockAdded, 256);
        thread::spawn(move || {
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
                            .map(|idx| idx.get_circulating_supply() as f64 / SOMPI_PER_JIO as f64)
                            .unwrap_or(0.0);
                        log_info(&format!(
                            "Accepted block {hash} (daa_score={daa}, txs={txs}, coinbase={reward_jio:.2} JIO, supply={supply_jio:.2} JIO)"
                        ));
                    }
                    Ok(_) => {}
                    Err(jio_utils::channel::ChannelError::Empty) => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(jio_utils::channel::ChannelError::Closed) | Err(_) => break,
                }
            }
            node.notifier.unsubscribe(sub_id);
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        Ok(())
    }
}

struct CpuMinerService<S: KeyValueStore + 'static> {
    node: Arc<JiopadNode<S>>,
    prefix: Prefix,
    shutdown: ShutdownSignal,
}

impl<S: KeyValueStore + 'static> Service for CpuMinerService<S> {
    fn name(&self) -> &'static str {
        "cpu-miner"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        let miner_node = Arc::clone(&self.node);
        let shutdown = self.shutdown.clone();
        let miner_addr = Address::from_pq_pubkey(self.prefix, 0x02, b"jiopad-miner").encode();
        log_info(&format!("CPU miner enabled (pay_address={miner_addr})"));
        thread::spawn(move || {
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
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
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
    core.bind_service(Box::new(GrpcService {
        listen_addr: args.grpc_listen,
        server: Arc::new(GrpcServer::new(Arc::clone(&rpc))),
        node: Arc::clone(node),
        shutdown: shutdown.clone(),
    }));
    core.bind_service(Box::new(WrpcService {
        listen_addr: args.rpc_listen,
        server: Arc::new(WrpcServer::new(rpc, WrpcEncoding::Json)),
        node: Arc::clone(node),
        shutdown,
    }));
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
        enable_dns_seeding: !args.disable_dns_seeding,
        node: Arc::clone(&node),
        shutdown: shutdown.clone(),
    }));
    bind_rpc(&mut core, args, &node);
    if let Some(listen_addr) = args.health_listen {
        core.bind_service(Box::new(HttpHealthService {
            listen_addr,
            shutdown: shutdown.clone(),
        }));
    }
    core.bind_service(Box::new(BlockEventLoggerService {
        node: Arc::clone(&node),
        shutdown: shutdown.clone(),
    }));
    core.bind_service(Box::new(PerfMonitorService {
        node: Arc::clone(&node),
        shutdown: shutdown.clone(),
    }));
    if args.mine {
        let prefix = match args.network.network_type {
            jio_consensus_core::network::NetworkType::Mainnet => Prefix::Mainnet,
            _ => Prefix::Testnet,
        };
        core.bind_service(Box::new(CpuMinerService {
            node,
            prefix,
            shutdown,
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
}

