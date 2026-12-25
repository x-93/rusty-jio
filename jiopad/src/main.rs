use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use jiopad::args::Args;
use jiopad::daemon::{create_core, log_info};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

fn main() {
    let args = match Args::parse_from(std::env::args()) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };
    if args.show_help {
        println!(
            "jiopad {}\nUsage: jiopad [--devnet|--testnet|--testnet11|--simnet] [--utxoindex|--no-utxoindex] [--mine|--no-dns-seeding] [--rpc-listen ADDR] [--p2p-listen ADDR] [--grpc-listen ADDR] [--health-listen ADDR] [--connect HOST:PORT]",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if args.show_version {
        println!("jiopad {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let mut core = match create_core(&args) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("failed to initialize jiopad: {err}");
            std::process::exit(1);
        }
    };

    let shutdown = core.shutdown_signal();
    let signal_received = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        if let Err(err) = flag::register(signal, Arc::clone(&signal_received)) {
            eprintln!("failed to register shutdown signal {signal}: {err}");
            std::process::exit(1);
        }
    }

    if let Err(err) = core.start() {
        eprintln!("failed to start jiopad services: {err}");
        std::process::exit(1);
    }
    log_info("jiopad core services started");

    while !shutdown.is_triggered() && !signal_received.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(250));
    }
    let _ = core.stop();
}

