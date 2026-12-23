use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use jio_addresses::{Address, Prefix};
use jio_miner::{Miner, MinerConfig};
use jio_rpc_core::RpcApi;
use jio_wrpc_client::WrpcClient;
use jio_wrpc_server::WrpcEncoding;

fn print_help() {
    println!(
        "jio-miner {}\nUsage: jio-miner [--rpc ADDR] [--address ADDR] [--threads N] [--workers N] [--delay-ms MS]",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let mut rpc_addr: SocketAddr = "127.0.0.1:17110".parse().unwrap();
    let mut pay_address: Option<String> = None;
    let mut threads = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let mut workers: usize = 2;
    let mut delay_ms: u64 = 0;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("jio-miner {}", env!("CARGO_PKG_VERSION"));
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
            "--address" => {
                pay_address = Some(it.next().unwrap_or_else(|| {
                    eprintln!("missing value for --address");
                    std::process::exit(2);
                }));
            }
            "--threads" => {
                let val = it.next().unwrap_or_else(|| {
                    eprintln!("missing value for --threads");
                    std::process::exit(2);
                });
                threads = val.parse::<usize>().unwrap_or(1).max(1);
            }
            "--workers" => {
                let val = it.next().unwrap_or_else(|| {
                    eprintln!("missing value for --workers");
                    std::process::exit(2);
                });
                workers = val.parse::<usize>().unwrap_or(2).max(1);
            }
            "--delay-ms" => {
                let val = it.next().unwrap_or_else(|| {
                    eprintln!("missing value for --delay-ms");
                    std::process::exit(2);
                });
                delay_ms = val.parse::<u64>().unwrap_or(0);
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    let pay_address = pay_address.unwrap_or_else(|| {
        Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"jio-miner-default").encode()
    });

    let client = WrpcClient::new(rpc_addr, WrpcEncoding::Json);
    let dag_info = loop {
        match client.get_block_dag_info() {
            Ok(info) => break info,
            Err(err) => {
                eprintln!("[miner] waiting for jiopad at {rpc_addr}: {err}");
                thread::sleep(Duration::from_secs(2));
            }
        }
    };

    println!(
        "jio-miner {} connected to {} ({} workers, {} threads, delay_ms={}, pay_address={})",
        env!("CARGO_PKG_VERSION"),
        rpc_addr,
        workers,
        threads,
        delay_ms,
        pay_address
    );

    let config = MinerConfig::new(rpc_addr, pay_address, threads)
        .with_workers(workers)
        .with_worker_delay_ms(delay_ms);
    let miner = Miner::new(config, dag_info.pruning_point_hash);
    let stop = Arc::new(AtomicBool::new(false));

    miner.run_dag_workers(stop, |res| match res {
        Ok(Some(report)) => {
            let secs = report.elapsed.as_secs_f64().max(1e-6);
            let hashrate = report.hashes_checked as f64 / secs;
            println!(
                "[miner] accepted {} (worker={}, parents={}, daa={}, nonce={}, hashes={}, {:.1} H/s)",
                report.hash,
                report.worker_id,
                report.parents_count,
                report.daa_score,
                report.nonce,
                report.hashes_checked,
                hashrate
            );
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!("[miner] RPC error: {err}");
        }
    });
}
