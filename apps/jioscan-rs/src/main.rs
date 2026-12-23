//! Native Rust BlockDAG Explorer & Real-Time JGI Dashboard (`jioscan`).
//!
//! Serves a real-time web UI + SSE/JSON API backed by `jiopad` wRPC.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jio_hashes::Hash;
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{
    GetBalancesByAddressesRequest, GetBlockRequest, RpcMempoolEntry, RpcPeerInfo,
};
use jio_wrpc_client::WrpcClient;
use jio_wrpc_server::WrpcEncoding;
use serde::Serialize;

const DASHBOARD_HTML: &str = include_str!("dashboard.html");
const MAX_DAG_BLOCKS: usize = 60;
const MAX_RECENT_TXS: usize = 50;
const POLL_INTERVAL: Duration = Duration::from_millis(1200);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DagBlockSummary {
    hash: String,
    version: u16,
    parents: Vec<String>,
    parent_levels: usize,
    hash_merkle_root: String,
    accepted_id_merkle_root: String,
    utxo_commitment: String,
    pruning_point: String,
    timestamp: u64,
    bits: u32,
    nonce: u64,
    daa_score: u64,
    blue_score: u64,
    blue_work: String,
    tx_count: usize,
    coinbase_reward_sompi: u64,
    total_output_sompi: u64,
    is_tip: bool,
    is_sink: bool,
    is_pruning_point: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecentTxSummary {
    tx_id: String,
    block_hash: String,
    block_daa_score: u64,
    timestamp: u64,
    inputs_count: usize,
    outputs_count: usize,
    total_output_sompi: u64,
    is_coinbase: bool,
    subnetwork_id: String,
}

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExplorerSnapshot {
    connected: bool,
    rpc_addr: String,
    updated_at_ms: u64,
    error: Option<String>,
    network_name: String,
    server_version: String,
    p2p_id: String,
    is_synced: bool,
    is_utxo_indexed: bool,
    mempool_size: u64,
    virtual_daa_score: u64,
    difficulty_bits: u32,
    sink: String,
    pruning_point_hash: String,
    tip_hashes: Vec<String>,
    window_tx_count: usize,
    window_coinbase_sompi: u64,
    jgi_build_available: bool,
    blocks: Vec<DagBlockSummary>,
    recent_txs: Vec<RecentTxSummary>,
    mempool: Vec<RpcMempoolEntry>,
    peers: Vec<RpcPeerInfo>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn jgi_build_dir() -> PathBuf {
    let local = PathBuf::from("apps/jgi/web/build");
    if local.exists() {
        return local;
    }
    PathBuf::from("../jgi/web/build")
}

fn collect_snapshot(client: &WrpcClient, rpc_addr: SocketAddr) -> ExplorerSnapshot {
    let mut snap = ExplorerSnapshot {
        rpc_addr: rpc_addr.to_string(),
        updated_at_ms: now_ms(),
        jgi_build_available: jgi_build_dir().join("index.html").is_file(),
        ..Default::default()
    };

    let info = match client.get_info() {
        Ok(i) => i,
        Err(err) => {
            snap.error = Some(format!("waiting for jiopad at {rpc_addr}: {err}"));
            return snap;
        }
    };

    let dag = match client.get_block_dag_info() {
        Ok(d) => d,
        Err(err) => {
            snap.error = Some(format!("get_block_dag_info failed: {err}"));
            return snap;
        }
    };

    snap.connected = true;
    snap.network_name = dag.network_name.clone();
    snap.server_version = info.server_version;
    snap.p2p_id = info.p2p_id;
    snap.is_synced = info.is_synced;
    snap.is_utxo_indexed = info.is_utxo_indexed;
    snap.mempool_size = info.mempool_size;
    snap.virtual_daa_score = dag.virtual_daa_score;
    snap.difficulty_bits = dag.difficulty_bits;
    snap.sink = dag.sink.to_string();
    snap.pruning_point_hash = dag.pruning_point_hash.to_string();
    snap.tip_hashes = dag.tip_hashes.iter().map(|h| h.to_string()).collect();

    if let Ok(mp) = client.get_mempool_entries() {
        snap.mempool = mp.entries;
    }
    if let Ok(peers) = client.get_peer_info() {
        snap.peers = peers.peers;
    }

    let tip_set: HashSet<Hash> = dag.tip_hashes.iter().copied().collect();
    let mut visited: HashSet<Hash> = HashSet::new();
    let mut queue: VecDeque<Hash> = dag.tip_hashes.into_iter().collect();
    let mut blocks = Vec::new();
    let mut recent_txs = Vec::new();

    while let Some(hash) = queue.pop_front() {
        if blocks.len() >= MAX_DAG_BLOCKS || !visited.insert(hash) {
            continue;
        }
        if let Ok(resp) = client.get_block(GetBlockRequest {
            hash,
            include_transactions: true,
        }) && let Some(block) = resp.block
        {
            let parents: Vec<Hash> = block.header.direct_parents().to_vec();
            for p in &parents {
                if !visited.contains(p) {
                    queue.push_back(*p);
                }
            }

            let mut coinbase_reward_sompi = 0u64;
            let mut total_output_sompi = 0u64;
            for tx in &block.transactions {
                let tx_out_sum: u64 = tx.outputs.iter().map(|o| o.value).fold(0u64, |a, v| a.saturating_add(v));
                total_output_sompi = total_output_sompi.saturating_add(tx_out_sum);
                let is_cb = tx.is_coinbase();
                if is_cb {
                    coinbase_reward_sompi = coinbase_reward_sompi.saturating_add(tx_out_sum);
                }
                if recent_txs.len() < MAX_RECENT_TXS {
                    recent_txs.push(RecentTxSummary {
                        tx_id: tx.id().to_string(),
                        block_hash: block.header.hash.to_string(),
                        block_daa_score: block.header.daa_score,
                        timestamp: block.header.timestamp,
                        inputs_count: tx.inputs.len(),
                        outputs_count: tx.outputs.len(),
                        total_output_sompi: tx_out_sum,
                        is_coinbase: is_cb,
                        subnetwork_id: format!("{:?}", tx.subnetwork_id),
                    });
                }
            }

            snap.window_tx_count += block.transactions.len();
            snap.window_coinbase_sompi = snap
                .window_coinbase_sompi
                .saturating_add(coinbase_reward_sompi);

            blocks.push(DagBlockSummary {
                hash: block.header.hash.to_string(),
                version: block.header.version,
                parents: parents.into_iter().map(|p| p.to_string()).collect(),
                parent_levels: block.header.parents_by_level.len(),
                hash_merkle_root: block.header.hash_merkle_root.to_string(),
                accepted_id_merkle_root: block.header.accepted_id_merkle_root.to_string(),
                utxo_commitment: block.header.utxo_commitment.to_string(),
                pruning_point: block.header.pruning_point.to_string(),
                timestamp: block.header.timestamp,
                bits: block.header.bits,
                nonce: block.header.nonce,
                daa_score: block.header.daa_score,
                blue_score: block.header.blue_score,
                blue_work: block.header.blue_work.to_string(),
                tx_count: block.transactions.len(),
                coinbase_reward_sompi,
                total_output_sompi,
                is_tip: tip_set.contains(&hash),
                is_sink: hash == dag.sink,
                is_pruning_point: hash == dag.pruning_point_hash,
            });
        }
    }

    blocks.sort_by(|a, b| b.daa_score.cmp(&a.daa_score).then_with(|| a.hash.cmp(&b.hash)));
    recent_txs.sort_by_key(|a| std::cmp::Reverse(a.block_daa_score));
    snap.blocks = blocks;
    snap.recent_txs = recent_txs;
    snap
}

fn parse_request_target(request_line: &str) -> Option<&str> {
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?;
    if method != "GET" {
        return None;
    }
    parts.next()
}

fn parse_query_param(target: &str, key: &str) -> Option<String> {
    let (_, query) = target.split_once('?')?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(url_decode(v));
        }
    }
    None
}

fn url_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn mime_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn serve_jgi_static(path: &str, stream: &mut TcpStream) {
    let base = jgi_build_dir();
    let Ok(canon_base) = fs::canonicalize(&base) else {
        let _ = write_http_response(
            stream,
            "404 Not Found",
            "text/plain",
            b"apps/jgi/web/build not found",
        );
        return;
    };
    let rel = path
        .strip_prefix("/jgi-app")
        .unwrap_or("")
        .trim_start_matches('/');
    let candidate = if rel.is_empty() {
        canon_base.join("index.html")
    } else {
        canon_base.join(rel)
    };
    let target = match fs::canonicalize(&candidate) {
        Ok(p) if p.starts_with(&canon_base) && p.is_file() => p,
        _ => canon_base.join("index.html"),
    };
    match fs::read(&target) {
        Ok(bytes) => {
            let _ = write_http_response(stream, "200 OK", mime_type(&target), &bytes);
        }
        Err(_) => {
            let _ = write_http_response(stream, "404 Not Found", "text/plain", b"Not Found");
        }
    }
}

fn is_spa_route(path: &str) -> bool {
    matches!(
        path,
        "/" | "/dag" | "/jgi" | "/blocks" | "/txs" | "/addresses" | "/mempool" | "/peers"
    ) || path.starts_with("/blocks/")
        || path.starts_with("/txs/")
        || path.starts_with("/addresses/")
}

fn handle_client(
    mut stream: TcpStream,
    rpc_addr: SocketAddr,
    shared: Arc<RwLock<ExplorerSnapshot>>,
) {
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }
    let Some(target) = parse_request_target(request_line.trim_end()) else {
        let _ = write_http_response(&mut stream, "405 Method Not Allowed", "text/plain", b"GET only");
        return;
    };

    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line == "\n" || line.is_empty()
        {
            break;
        }
    }

    let path = target.split('?').next().unwrap_or(target);
    if path == "/jgi-app" || path.starts_with("/jgi-app/") {
        serve_jgi_static(path, &mut stream);
        return;
    }
    if is_spa_route(path) {
        let _ = write_http_response(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            DASHBOARD_HTML.as_bytes(),
        );
        return;
    }
    match path {
        "/api/snapshot" => {
            let payload = {
                let guard = shared.read().expect("snapshot lock poisoned");
                serde_json::to_vec(&*guard).unwrap_or_else(|_| b"{}".to_vec())
            };
            let _ = write_http_response(&mut stream, "200 OK", "application/json", &payload);
        }
        "/api/events" => {
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n";
            if stream.write_all(header.as_bytes()).is_err() {
                return;
            }
            loop {
                let json = {
                    let guard = shared.read().expect("snapshot lock poisoned");
                    serde_json::to_string(&*guard).unwrap_or_else(|_| "{}".to_string())
                };
                let frame = format!("data: {json}\n\n");
                if stream.write_all(frame.as_bytes()).is_err() || stream.flush().is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(1500));
            }
        }
        "/api/block" => {
            let Some(hash_str) = parse_query_param(target, "hash") else {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"missing hash parameter"}"#,
                );
                return;
            };
            let Ok(hash) = Hash::from_str(hash_str.trim()) else {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"invalid block hash"}"#,
                );
                return;
            };
            let client = WrpcClient::new(rpc_addr, WrpcEncoding::Json);
            match client.get_block(GetBlockRequest {
                hash,
                include_transactions: true,
            }) {
                Ok(resp) => {
                    let body = serde_json::to_vec(&resp).unwrap_or_else(|_| b"{}".to_vec());
                    let _ = write_http_response(&mut stream, "200 OK", "application/json", &body);
                }
                Err(err) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "error": err.to_string() }))
                        .unwrap_or_else(|_| b"{}".to_vec());
                    let _ = write_http_response(&mut stream, "502 Bad Gateway", "application/json", &body);
                }
            }
        }
        "/api/tx" => {
            let Some(tx_id_str) = parse_query_param(target, "id") else {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"missing id parameter"}"#,
                );
                return;
            };
            let needle = tx_id_str.trim();
            let (summary_opt, mempool_opt) = {
                let guard = shared.read().expect("snapshot lock poisoned");
                (
                    guard.recent_txs.iter().find(|t| t.tx_id == needle).cloned(),
                    guard
                        .mempool
                        .iter()
                        .find(|m| m.transaction_id.to_string() == needle)
                        .cloned(),
                )
            };
            if let Some(summary) = summary_opt {
                let mut full_tx = None;
                if let Ok(bhash) = Hash::from_str(&summary.block_hash) {
                    let client = WrpcClient::new(rpc_addr, WrpcEncoding::Json);
                    if let Ok(resp) = client.get_block(GetBlockRequest {
                        hash: bhash,
                        include_transactions: true,
                    }) && let Some(blk) = resp.block
                    {
                        full_tx = blk
                            .transactions
                            .into_iter()
                            .find(|t| t.id().to_string() == needle);
                    }
                }
                let body = serde_json::to_vec(&serde_json::json!({
                    "source": "recent_block",
                    "tx": summary,
                    "transaction": full_tx,
                }))
                .unwrap_or_else(|_| b"{}".to_vec());
                let _ = write_http_response(&mut stream, "200 OK", "application/json", &body);
            } else if let Some(mp) = mempool_opt {
                let body =
                    serde_json::to_vec(&serde_json::json!({ "source": "mempool", "entry": mp }))
                        .unwrap_or_else(|_| b"{}".to_vec());
                let _ = write_http_response(&mut stream, "200 OK", "application/json", &body);
            } else {
                let body = serde_json::to_vec(&serde_json::json!({
                    "error": "transaction not found in recent window or mempool"
                }))
                .unwrap_or_else(|_| b"{}".to_vec());
                let _ = write_http_response(&mut stream, "404 Not Found", "application/json", &body);
            }
        }
        "/api/address" => {
            let Some(addr) = parse_query_param(target, "addr") else {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json",
                    br#"{"error":"missing addr parameter"}"#,
                );
                return;
            };
            let client = WrpcClient::new(rpc_addr, WrpcEncoding::Json);
            match client.get_balances_by_addresses(GetBalancesByAddressesRequest {
                addresses: vec![addr.trim().to_string()],
            }) {
                Ok(resp) => {
                    let body = serde_json::to_vec(&resp).unwrap_or_else(|_| b"{}".to_vec());
                    let _ = write_http_response(&mut stream, "200 OK", "application/json", &body);
                }
                Err(err) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "error": err.to_string() }))
                        .unwrap_or_else(|_| b"{}".to_vec());
                    let _ = write_http_response(&mut stream, "502 Bad Gateway", "application/json", &body);
                }
            }
        }
        _ => {
            let _ = write_http_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
        }
    }
}

fn print_help() {
    println!(
        "jioscan {}\nUsage: jioscan [--rpc ADDR] [--listen ADDR]",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let mut rpc_addr: SocketAddr = "127.0.0.1:17110".parse().unwrap();
    let mut listen_addr: SocketAddr = "127.0.0.1:8080".parse().unwrap();

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("jioscan {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--rpc" => {
                let val = it.next().unwrap_or_else(|| {
                    eprintln!("missing value for --rpc");
                    std::process::exit(2);
                });
                rpc_addr = val.parse().unwrap_or_else(|e| {
                    eprintln!("invalid --rpc address: {e}");
                    std::process::exit(2);
                });
            }
            "--listen" => {
                let val = it.next().unwrap_or_else(|| {
                    eprintln!("missing value for --listen");
                    std::process::exit(2);
                });
                listen_addr = val.parse().unwrap_or_else(|e| {
                    eprintln!("invalid --listen address: {e}");
                    std::process::exit(2);
                });
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    let shared = Arc::new(RwLock::new(ExplorerSnapshot {
        rpc_addr: rpc_addr.to_string(),
        updated_at_ms: now_ms(),
        error: Some(format!("connecting to jiopad at {rpc_addr}...")),
        ..Default::default()
    }));

    let poller_shared = Arc::clone(&shared);
    thread::spawn(move || {
        let client = WrpcClient::new(rpc_addr, WrpcEncoding::Json);
        loop {
            let snap = collect_snapshot(&client, rpc_addr);
            if let Ok(mut guard) = poller_shared.write() {
                *guard = snap;
            }
            thread::sleep(POLL_INTERVAL);
        }
    });

    let listener = TcpListener::bind(listen_addr).unwrap_or_else(|e| {
        eprintln!("failed to bind jioscan on {listen_addr}: {e}");
        std::process::exit(1);
    });
    println!("jioscan real-time BlockDAG dashboard listening on http://{listen_addr} (rpc={rpc_addr})");

    for stream in listener.incoming().flatten() {
        let shared_clone = Arc::clone(&shared);
        thread::spawn(move || handle_client(stream, rpc_addr, shared_clone));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_get_target_and_query_params() {
        assert_eq!(
            parse_request_target("GET /api/block?hash=abc123 HTTP/1.1"),
            Some("/api/block?hash=abc123")
        );
        assert_eq!(parse_request_target("POST /api/block HTTP/1.1"), None);
        assert_eq!(
            parse_query_param("/api/address?addr=jio%3Aqq123", "addr"),
            Some("jio:qq123".to_string())
        );
    }

    #[test]
    fn snapshot_serializes_to_camel_case_json() {
        let snap = ExplorerSnapshot {
            connected: true,
            rpc_addr: "127.0.0.1:17110".to_string(),
            virtual_daa_score: 42,
            window_tx_count: 5,
            ..Default::default()
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("\"virtualDaaScore\":42"));
        assert!(json.contains("\"windowTxCount\":5"));
        assert!(json.contains("\"connected\":true"));
    }
}
